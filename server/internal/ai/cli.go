package ai

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/user"
	"path/filepath"
	"slices"
	"sort"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
)

// Subscription providers run the official CLI the user is already signed in to: Claude Code
// (`claude -p`) for a Claude plan, Codex (`codex exec`) for a ChatGPT plan. The server never
// reads their credentials; the CLI uses its own login, exactly as when the user runs it.
//
// The text these calls carry (job postings, emails, CVs) is written by strangers, and both
// CLIs are agents that can read files and run commands. Each run is therefore locked down:
// no tools, no MCP servers, plugins, hooks or saved sessions, an empty temporary working
// directory and a scrubbed environment. The lockdown is also checked on every call from
// the CLI's own event stream: Claude must report an empty tool list before it answers, and
// Codex must produce nothing but messages. A run that breaks either rule is discarded.

const (
	// cliTimeout bounds one CLI run, including its start-up; callers may cut it shorter.
	cliTimeout = 3 * time.Minute
	// maxCLIOutput caps the event stream read from a CLI.
	maxCLIOutput = 8 << 20
	// usageCeiling is the share of a Claude usage window the agent may use. Above it the
	// agent pauses until the window resets, leaving the rest for the user's own work.
	usageCeiling = 0.8
)

// CLIProviders are the Agent Settings provider names backed by a local CLI.
var CLIProviders = []string{"claude", "codex"}

// IsCLI reports whether provider runs through a local CLI rather than an HTTP API.
func IsCLI(provider string) bool { return slices.Contains(CLIProviders, provider) }

// claudeModels are the aliases Claude Code resolves to the latest model of each family.
var claudeModels = []string{"sonnet", "opus", "haiku", "fable"}

// codexLockdown turns off every Codex feature that gives the model a tool: shell and code
// execution, file viewing, browsers, computer use, apps, plugins and hooks. An unknown name
// makes Codex refuse to start, so a renamed feature fails loudly instead of staying on.
var codexLockdown = []string{
	"shell_tool", "unified_exec", "unified_exec_tty", "shell_snapshot", "code_mode_host",
	"view_image", "image_generation", "computer_use", "browser_use", "browser_use_external",
	"browser_use_full_cdp_access", "in_app_browser", "apps", "plugins", "remote_plugin",
	"plugin_sharing", "hooks", "sleep_tool", "tool_suggest", "skill_mcp_dependency_install",
	"in_app_local_automation", "goals", "multi_agent",
}

// codexItemsAllowed are the only event items a locked-down Codex run may produce ("error"
// items are warnings, including a refused tool call). Anything else (command_execution,
// file_change, mcp_tool_call, web_search, ...) means a tool ran.
var codexItemsAllowed = []string{"agent_message", "reasoning", "error"}

// cliRuntime is shared by every CLI provider: one run at a time per CLI (they share the
// user's plan), and the last Claude usage figures, so the agent stops before it uses up
// the user's window.
type cliRuntime struct {
	gates map[string]chan struct{}
	mu    sync.Mutex
	// windows holds Claude's usage per window ("five_hour", "seven_day") from its last run.
	windows map[string]usageWindow
	now     func() time.Time
}

type usageWindow struct {
	Utilization float64
	ResetsAt    time.Time
	Status      string
}

func newCLIRuntime() *cliRuntime {
	gates := map[string]chan struct{}{}
	for _, p := range CLIProviders {
		gates[p] = make(chan struct{}, 1)
	}
	return &cliRuntime{gates: gates, windows: map[string]usageWindow{}, now: time.Now}
}

// admit refuses a Claude run while a usage window is above the ceiling or exhausted.
func (rt *cliRuntime) admit(provider string) error {
	if provider != "claude" {
		return nil
	}
	rt.mu.Lock()
	defer rt.mu.Unlock()
	now := rt.now()
	for name, w := range rt.windows {
		if !w.ResetsAt.After(now) {
			continue
		}
		if w.Status == "rejected" || w.Utilization >= usageCeiling {
			return &apperr.Error{Kind: apperr.RateLimited, Message: fmt.Sprintf(
				"Claude usage is at %.0f%% of your %s window; the agent waits until %s so the rest stays yours",
				w.Utilization*100, strings.ReplaceAll(name, "_", "-"), w.ResetsAt.Local().Format("Jan 2 15:04"))}
		}
	}
	return nil
}

func (rt *cliRuntime) record(windows map[string]usageWindow) {
	rt.mu.Lock()
	defer rt.mu.Unlock()
	for name, w := range windows {
		rt.windows[name] = w
	}
}

// CLI is one subscription model: a CLI binary and the model to ask for ("" leaves the
// CLI's own default).
type CLI struct {
	rt       *cliRuntime
	provider string
	bin      string
	model    string
}

// provider builds a CLI model; "default" means the CLI's own default model.
func (rt *cliRuntime) provider(provider, bin, model string) *CLI {
	if model == "default" {
		model = ""
	}
	return &CLI{rt: rt, provider: provider, bin: bin, model: model}
}

// Complete runs the CLI once, locked down, and returns its answer.
func (c *CLI) Complete(ctx context.Context, system, user string) (Completion, error) {
	if err := c.rt.admit(c.provider); err != nil {
		return Completion{}, err
	}
	gate := c.rt.gates[c.provider]
	select {
	case gate <- struct{}{}:
	case <-ctx.Done():
		return Completion{}, ctx.Err()
	}
	defer func() { <-gate }()

	ctx, cancel := context.WithTimeout(ctx, cliTimeout)
	defer cancel()
	dir, err := os.MkdirTemp("", "career-island-model-")
	if err != nil {
		return Completion{}, err
	}
	defer os.RemoveAll(dir)

	args, stdin, err := c.command(dir, system, user)
	if err != nil {
		return Completion{}, err
	}
	stdout, stderr, runErr := runCLI(ctx, c.bin, dir, args, stdin)
	if ctx.Err() != nil {
		return Completion{}, apperr.UpstreamErr(c.provider+" timed out", ctx.Err())
	}
	var out Completion
	var parseErr error
	if c.provider == "claude" {
		var windows map[string]usageWindow
		out, windows, parseErr = parseClaude(stdout)
		c.rt.record(windows)
	} else {
		out, parseErr = parseCodex(stdout)
	}
	if errors.Is(parseErr, errLockdown) {
		return Completion{}, apperr.UpstreamErr(c.provider+" lockdown check failed; the answer was discarded", parseErr)
	}
	if parseErr != nil {
		if runErr != nil && len(stderr) > 0 {
			parseErr = fmt.Errorf("%w (%s)", parseErr, firstLine(stderr))
		}
		return Completion{}, apperr.UpstreamErr(c.provider, parseErr)
	}
	if out.Model == "" {
		out.Model = c.provider + "/" + orDefault(c.model, "default")
	}
	return out, nil
}

// command builds the locked-down invocation. The prompt goes on stdin, never into argv,
// where other processes can read it.
func (c *CLI) command(dir, system, user string) (args []string, stdin string, err error) {
	switch c.provider {
	case "claude":
		args = []string{"-p", "--output-format", "stream-json", "--verbose",
			"--tools", "", "--strict-mcp-config", "--safe-mode", "--disable-slash-commands",
			"--no-session-persistence", "--permission-prompts", "none", "--system-prompt", system}
		if c.model != "" {
			args = append(args, "--model", c.model)
		}
		return args, user, nil
	case "codex":
		args = []string{"exec", "--json", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config",
			"--ignore-rules", "--sandbox", "read-only", "--cd", dir, "-c", `web_search="disabled"`}
		for _, f := range codexLockdown {
			args = append(args, "--disable", f)
		}
		if c.model != "" {
			args = append(args, "--model", c.model)
		}
		// Codex has no system prompt flag; the instructions lead the message.
		return append(args, "-"), "Instructions:\n" + system + "\n\n---\n\n" + user, nil
	}
	return nil, "", fmt.Errorf("unknown CLI provider %q", c.provider)
}

// runCLI runs bin in dir with a scrubbed environment. Cancelling ctx kills the whole
// process group, so helpers the CLI started (node, its sandbox) die with it.
func runCLI(ctx context.Context, bin, dir string, args []string, stdin string) (stdout, stderr []byte, err error) {
	out := &cappedBuffer{limit: maxCLIOutput}
	errOut := &cappedBuffer{limit: 16 << 10}
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Dir = dir
	cmd.Env = cliEnv(bin, dir)
	cmd.Stdin = strings.NewReader(stdin)
	cmd.Stdout = out
	cmd.Stderr = errOut
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.Cancel = func() error { return syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL) }
	cmd.WaitDelay = 5 * time.Second
	err = cmd.Run()
	if out.exceeded {
		return nil, errOut.Bytes(), errors.New("output too large")
	}
	return out.Bytes(), errOut.Bytes(), err
}

// cliEnv is all a CLI gets from the server's environment: enough to find its own login
// (HOME, USER for the Keychain entry, CODEX_HOME / CLAUDE_CONFIG_DIR when set) and its
// runtime (node sits next to an npm-installed codex). Database URLs, keys and tokens in the
// server's environment never reach it.
func cliEnv(bin, dir string) []string {
	env := []string{
		"PATH=" + filepath.Dir(bin) + ":/usr/bin:/bin:/usr/sbin:/sbin",
		"TMPDIR=" + dir,
		"LANG=en_US.UTF-8",
	}
	for _, k := range []string{"HOME", "USER", "LOGNAME", "CODEX_HOME", "CLAUDE_CONFIG_DIR"} {
		v := os.Getenv(k)
		if v == "" && (k == "USER" || k == "LOGNAME") {
			// Claude Code finds its Keychain login by user name.
			if u, err := user.Current(); err == nil {
				v = u.Username
			}
		}
		if v != "" {
			env = append(env, k+"="+v)
		}
	}
	return env
}

// errLockdown marks a run whose event stream shows tools were available or used.
var errLockdown = errors.New("lockdown violated")

type claudeEvent struct {
	Type       string            `json:"type"`
	Subtype    string            `json:"subtype"`
	Tools      []json.RawMessage `json:"tools"`
	MCPServers []json.RawMessage `json:"mcp_servers"`
	Message    *struct {
		Model   string `json:"model"`
		Content []struct {
			Type string `json:"type"`
		} `json:"content"`
	} `json:"message"`
	Result  string `json:"result"`
	IsError bool   `json:"is_error"`
	Usage   *struct {
		InputTokens  int `json:"input_tokens"`
		OutputTokens int `json:"output_tokens"`
	} `json:"usage"`
	RateLimit *struct {
		UnifiedWindows map[string]struct {
			Utilization float64 `json:"utilization"`
			ResetsAt    int64   `json:"resetsAt"`
			Status      string  `json:"status"`
		} `json:"unifiedWindows"`
	} `json:"rate_limit_info"`
}

// parseClaude reads `claude -p --output-format stream-json --verbose`. The session's init
// event must list no tools and no MCP servers before any answer, and no assistant turn may
// contain a tool call; the final result event carries the answer.
func parseClaude(stream []byte) (Completion, map[string]usageWindow, error) {
	var out Completion
	windows := map[string]usageWindow{}
	var initSeen, done bool
	sc := bufio.NewScanner(bytes.NewReader(stream))
	sc.Buffer(make([]byte, 64<<10), maxCLIOutput)
	for sc.Scan() {
		var e claudeEvent
		if json.Unmarshal(sc.Bytes(), &e) != nil {
			continue
		}
		switch {
		case e.Type == "system" && e.Subtype == "init":
			if len(e.Tools) > 0 || len(e.MCPServers) > 0 {
				return Completion{}, windows, fmt.Errorf("%w: claude offered %d tools and %d MCP servers", errLockdown, len(e.Tools), len(e.MCPServers))
			}
			initSeen = true
		case e.Type == "assistant" && e.Message != nil:
			if !initSeen {
				return Completion{}, windows, fmt.Errorf("%w: claude answered before reporting its tools", errLockdown)
			}
			for _, part := range e.Message.Content {
				if strings.HasSuffix(part.Type, "tool_use") {
					return Completion{}, windows, fmt.Errorf("%w: claude called a tool (%s)", errLockdown, part.Type)
				}
			}
			out.Model = e.Message.Model
		case e.Type == "rate_limit_event" && e.RateLimit != nil:
			for name, w := range e.RateLimit.UnifiedWindows {
				windows[name] = usageWindow{Utilization: w.Utilization, ResetsAt: time.Unix(w.ResetsAt, 0), Status: w.Status}
			}
		case e.Type == "result":
			if e.IsError {
				return Completion{}, windows, errors.New(firstLine([]byte(e.Result)))
			}
			if !initSeen {
				return Completion{}, windows, fmt.Errorf("%w: claude never reported its tools", errLockdown)
			}
			out.Text, done = e.Result, true
			if e.Usage != nil {
				out.Usage = Usage{InputTokens: e.Usage.InputTokens, OutputTokens: e.Usage.OutputTokens}
			}
		}
	}
	if !done {
		return Completion{}, windows, errors.New("claude ended without a result")
	}
	return out, windows, nil
}

type codexEvent struct {
	Type string `json:"type"`
	Item *struct {
		Type string `json:"type"`
		Text string `json:"text"`
	} `json:"item"`
	Message string `json:"message"`
	Error   *struct {
		Message string `json:"message"`
	} `json:"error"`
	Usage *struct {
		InputTokens  int `json:"input_tokens"`
		OutputTokens int `json:"output_tokens"`
	} `json:"usage"`
}

// parseCodex reads `codex exec --json`. Any item other than a message, reasoning or a
// warning means a tool ran; the answer is the last agent message of a completed turn.
func parseCodex(stream []byte) (Completion, error) {
	var out Completion
	var done bool
	var failure string
	sc := bufio.NewScanner(bytes.NewReader(stream))
	sc.Buffer(make([]byte, 64<<10), maxCLIOutput)
	for sc.Scan() {
		var e codexEvent
		if json.Unmarshal(sc.Bytes(), &e) != nil {
			continue
		}
		switch e.Type {
		case "item.started", "item.updated", "item.completed":
			if e.Item == nil {
				continue
			}
			if !slices.Contains(codexItemsAllowed, e.Item.Type) {
				return Completion{}, fmt.Errorf("%w: codex ran a %s", errLockdown, e.Item.Type)
			}
			if e.Type == "item.completed" && e.Item.Type == "agent_message" {
				out.Text = e.Item.Text
			}
		case "turn.completed":
			done = true
			if e.Usage != nil {
				out.Usage = Usage{InputTokens: e.Usage.InputTokens, OutputTokens: e.Usage.OutputTokens}
			}
		case "turn.failed":
			if e.Error != nil {
				failure = e.Error.Message
			}
		case "error":
			if failure == "" {
				failure = e.Message
			}
		}
	}
	switch {
	case failure != "" && !done:
		return Completion{}, errors.New(firstLine([]byte(failure)))
	case !done:
		return Completion{}, errors.New("codex ended without completing its turn")
	}
	return out, nil
}

// FindCLI locates provider's CLI where its installers put it. The launch agent's PATH is
// minimal, so a shell lookup alone would miss most installs.
func FindCLI(provider string) (string, error) {
	home, _ := os.UserHomeDir()
	var candidates []string
	switch provider {
	case "claude":
		candidates = []string{home + "/.local/bin/claude", home + "/.claude/local/claude",
			"/opt/homebrew/bin/claude", "/usr/local/bin/claude"}
	case "codex":
		nvm, _ := filepath.Glob(home + "/.nvm/versions/node/*/bin/codex")
		sort.Slice(nvm, func(i, j int) bool { return modTime(nvm[i]).After(modTime(nvm[j])) })
		candidates = append([]string{"/opt/homebrew/bin/codex", "/usr/local/bin/codex", home + "/.local/bin/codex",
			home + "/.bun/bin/codex", home + "/.volta/bin/codex"}, nvm...)
	default:
		return "", fmt.Errorf("unknown CLI provider %q", provider)
	}
	for _, c := range candidates {
		if CheckCLIPath(provider, c) == nil {
			return c, nil
		}
	}
	if p, err := exec.LookPath(provider); err == nil && CheckCLIPath(provider, p) == nil {
		return p, nil
	}
	return "", apperr.Invalid("%s CLI not found; install it and sign in (`%s`), or give its full path", provider, loginHint(provider))
}

// CheckCLIPath accepts only an absolute path to an executable named after the provider's
// CLI, so a settings request cannot make the server run an arbitrary program.
func CheckCLIPath(provider, p string) error {
	if !IsCLI(provider) || !filepath.IsAbs(p) || filepath.Base(p) != provider {
		return apperr.Invalid("%s path must be an absolute path to a file named %s", provider, provider)
	}
	fi, err := os.Stat(p)
	if err != nil || !fi.Mode().IsRegular() || fi.Mode().Perm()&0o111 == 0 {
		return apperr.Invalid("%s is not an executable file", p)
	}
	return nil
}

// cliSignedIn asks the CLI whether it has a usable login.
func cliSignedIn(ctx context.Context, provider, bin string) error {
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	dir, err := os.MkdirTemp("", "career-island-model-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(dir)
	args := map[string][]string{"claude": {"auth", "status"}, "codex": {"login", "status"}}[provider]
	stdout, stderr, err := runCLI(ctx, bin, dir, args, "")
	if provider == "claude" {
		var s struct {
			LoggedIn bool `json:"loggedIn"`
		}
		if json.Unmarshal(stdout, &s) == nil && s.LoggedIn {
			return nil
		}
	} else if err == nil && bytes.Contains(append(stdout, stderr...), []byte("Logged in")) {
		return nil
	}
	return apperr.Invalid("%s is not signed in; run `%s` in Terminal", provider, loginHint(provider))
}

// cliModels lists the models a provider offers: Claude Code's family aliases, or the
// models Codex last listed for this ChatGPT account ("default" = Codex's own choice).
func cliModels(provider string) []string {
	if provider == "claude" {
		return slices.Clone(claudeModels)
	}
	dir := os.Getenv("CODEX_HOME")
	if dir == "" {
		home, _ := os.UserHomeDir()
		dir = filepath.Join(home, ".codex")
	}
	models := []string{"default"}
	raw, err := os.ReadFile(filepath.Join(dir, "models_cache.json"))
	var cache struct {
		Models []struct {
			Slug       string `json:"slug"`
			Visibility string `json:"visibility"`
			Priority   int    `json:"priority"`
		} `json:"models"`
	}
	if err != nil || json.Unmarshal(raw, &cache) != nil {
		return models
	}
	sort.SliceStable(cache.Models, func(i, j int) bool { return cache.Models[i].Priority < cache.Models[j].Priority })
	for _, m := range cache.Models {
		if m.Visibility == "list" && m.Slug != "" {
			models = append(models, m.Slug)
		}
	}
	return models
}

func loginHint(provider string) string {
	if provider == "codex" {
		return "codex login"
	}
	return "claude /login"
}

func modTime(p string) time.Time {
	fi, err := os.Stat(p)
	if err != nil {
		return time.Time{}
	}
	return fi.ModTime()
}

func firstLine(b []byte) string {
	s := strings.TrimSpace(string(b))
	if i := strings.IndexByte(s, '\n'); i >= 0 {
		s = s[:i]
	}
	if len(s) > 300 {
		s = s[:300]
	}
	return s
}

func orDefault(s, fallback string) string {
	if s == "" {
		return fallback
	}
	return s
}

// cappedBuffer collects output up to limit, then fails writes so the CLI stops.
type cappedBuffer struct {
	bytes.Buffer
	limit    int
	exceeded bool
}

func (b *cappedBuffer) Write(p []byte) (int, error) {
	if b.Len()+len(p) > b.limit {
		b.exceeded = true
		return 0, errors.New("output too large")
	}
	return b.Buffer.Write(p)
}
