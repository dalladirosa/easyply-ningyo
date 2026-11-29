package ai

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
)

// fakeCLI writes an executable named name that records how it was run (args, env, cwd,
// stdin) next to itself, runs body, and returns its path.
func fakeCLI(t *testing.T, name, body string) string {
	t.Helper()
	dir := t.TempDir()
	path := filepath.Join(dir, name)
	script := "#!/bin/sh\nhere=$(dirname \"$0\")\n" +
		"printf '%s\\n' \"$@\" > \"$here/args\"\nenv > \"$here/env\"\npwd > \"$here/pwd\"\ncat > \"$here/stdin\"\n" + body
	if err := os.WriteFile(path, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	return path
}

func recorded(t *testing.T, bin, file string) string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join(filepath.Dir(bin), file))
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

func emit(lines ...string) string {
	var b strings.Builder
	for _, l := range lines {
		b.WriteString("echo '" + l + "'\n")
	}
	return b.String()
}

const (
	claudeInit   = `{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}`
	claudeAnswer = `{"type":"assistant","message":{"model":"claude-test","content":[{"type":"text"}]}}`
	claudeResult = `{"type":"result","subtype":"success","is_error":false,"result":"hello","usage":{"input_tokens":3,"output_tokens":1}}`
)

func TestClaudeRunsLockedDownWithAScrubbedEnvironment(t *testing.T) {
	t.Setenv("ENCRYPTION_KEY", "must-not-leak")
	t.Setenv("DATABASE_URL", "postgres://must-not-leak")
	bin := fakeCLI(t, "claude", emit(claudeInit, claudeAnswer, claudeResult))
	c := newCLIRuntime().provider("claude", bin, "sonnet")

	out, err := c.Complete(context.Background(), "SYSTEM", "job posting text")
	if err != nil {
		t.Fatal(err)
	}
	if out.Text != "hello" || out.Model != "claude-test" || out.Usage.InputTokens != 3 {
		t.Fatalf("completion: %+v", out)
	}
	args := strings.Split(strings.TrimSuffix(recorded(t, bin, "args"), "\n"), "\n")
	for _, want := range [][]string{{"-p"}, {"--tools", ""}, {"--strict-mcp-config"}, {"--safe-mode"},
		{"--no-session-persistence"}, {"--permission-prompts", "none"}, {"--system-prompt", "SYSTEM"}, {"--model", "sonnet"}} {
		if !containsRun(args, want) {
			t.Errorf("args lack %q: %q", want, args)
		}
	}
	if got := recorded(t, bin, "stdin"); got != "job posting text" {
		t.Fatalf("prompt not sent on stdin: %q", got)
	}
	if slices.Contains(args, "job posting text") {
		t.Fatal("prompt leaked into argv")
	}
	env := recorded(t, bin, "env")
	if strings.Contains(env, "must-not-leak") || !strings.Contains(env, "HOME=") || !strings.Contains(env, "USER=") {
		t.Fatalf("environment not scrubbed or missing login vars:\n%s", env)
	}
	if cwd := strings.TrimSpace(recorded(t, bin, "pwd")); !strings.Contains(cwd, "career-island-model-") {
		t.Fatalf("ran in %q, want a fresh temporary directory", cwd)
	} else if _, err := os.Stat(cwd); !os.IsNotExist(err) {
		t.Fatal("temporary working directory left behind")
	}
}

func TestClaudeLockdownViolationsDiscardTheAnswer(t *testing.T) {
	for name, stream := range map[string]string{
		"tools offered":   emit(`{"type":"system","subtype":"init","tools":["Read"],"mcp_servers":[]}`, claudeAnswer, claudeResult),
		"mcp offered":     emit(`{"type":"system","subtype":"init","tools":[],"mcp_servers":[{"name":"x"}]}`, claudeAnswer, claudeResult),
		"tool called":     emit(claudeInit, `{"type":"assistant","message":{"content":[{"type":"tool_use"}]}}`, claudeResult),
		"no tools report": emit(claudeAnswer, claudeResult),
		"result w/o init": emit(claudeResult),
	} {
		t.Run(name, func(t *testing.T) {
			bin := fakeCLI(t, "claude", stream)
			_, err := newCLIRuntime().provider("claude", bin, "").Complete(context.Background(), "s", "u")
			if !errors.Is(err, errLockdown) {
				t.Fatalf("want a lockdown failure, got %v", err)
			}
		})
	}
}

func TestClaudeErrorResultSurfacesItsMessage(t *testing.T) {
	bin := fakeCLI(t, "claude", emit(claudeInit,
		`{"type":"result","is_error":true,"result":"Failed to authenticate: OAuth session expired"}`)+"exit 1\n")
	_, err := newCLIRuntime().provider("claude", bin, "").Complete(context.Background(), "s", "u")
	if e := apperr.From(err); e.Kind != apperr.Upstream || !strings.Contains(err.Error(), "OAuth session expired") {
		t.Fatalf("want an upstream error naming the cause, got %v", err)
	}
}

// Above the usage ceiling the agent stops calling Claude until the window resets.
func TestClaudeUsageCeilingPausesTheAgent(t *testing.T) {
	window := func(u float64) string {
		return fmt.Sprintf(`{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":`+
			`{"utilization":%g,"resetsAt":%d,"status":"allowed"}}}}`, u, time.Now().Add(time.Hour).Unix())
	}
	bin := fakeCLI(t, "claude", "echo run >> \"$here/runs\"\n"+emit(claudeInit, window(0.85), claudeAnswer, claudeResult))
	rt := newCLIRuntime()
	if _, err := rt.provider("claude", bin, "").Complete(context.Background(), "s", "u"); err != nil {
		t.Fatalf("first call: %v", err)
	}
	_, err := rt.provider("claude", bin, "").Complete(context.Background(), "s", "u")
	if e := apperr.From(err); e.Kind != apperr.RateLimited {
		t.Fatalf("want rate limited above the ceiling, got %v", err)
	}
	if runs := strings.Count(recorded(t, bin, "runs"), "run"); runs != 1 {
		t.Fatalf("the CLI ran %d times; the paused call must not start it", runs)
	}
	rt.now = func() time.Time { return time.Now().Add(2 * time.Hour) } // the window has reset
	if _, err := rt.provider("claude", bin, "").Complete(context.Background(), "s", "u"); err != nil {
		t.Fatalf("after the reset: %v", err)
	}
}

const (
	codexStart  = `{"type":"thread.started"}`
	codexTurn   = `{"type":"turn.started"}`
	codexAnswer = `{"type":"item.completed","item":{"type":"agent_message","text":"hi from codex"}}`
	codexDone   = `{"type":"turn.completed","usage":{"input_tokens":30,"output_tokens":2}}`
)

func TestCodexRunsWithEveryToolFeatureOff(t *testing.T) {
	bin := fakeCLI(t, "codex", emit(codexStart, codexTurn, `{"type":"item.completed","item":{"type":"reasoning"}}`, codexAnswer, codexDone))
	out, err := newCLIRuntime().provider("codex", bin, "default").Complete(context.Background(), "SYSTEM", "posting")
	if err != nil {
		t.Fatal(err)
	}
	if out.Text != "hi from codex" || out.Usage.InputTokens != 30 {
		t.Fatalf("completion: %+v", out)
	}
	args := strings.Split(strings.TrimSuffix(recorded(t, bin, "args"), "\n"), "\n")
	for _, f := range codexLockdown {
		if !containsRun(args, []string{"--disable", f}) {
			t.Errorf("feature %s not disabled", f)
		}
	}
	for _, want := range [][]string{{"--sandbox", "read-only"}, {"--ignore-user-config"}, {"--ephemeral"}, {"-c", `web_search="disabled"`}} {
		if !containsRun(args, want) {
			t.Errorf("args lack %q", want)
		}
	}
	if slices.Contains(args, "--model") {
		t.Fatal(`"default" must leave Codex's own model`)
	}
	if stdin := recorded(t, bin, "stdin"); !strings.HasPrefix(stdin, "Instructions:\nSYSTEM") || !strings.HasSuffix(stdin, "posting") {
		t.Fatalf("stdin: %q", stdin)
	}
}

func TestCodexToolItemsDiscardTheAnswer(t *testing.T) {
	for _, item := range []string{"command_execution", "file_change", "mcp_tool_call", "web_search"} {
		t.Run(item, func(t *testing.T) {
			bin := fakeCLI(t, "codex", emit(codexStart, codexTurn,
				`{"type":"item.started","item":{"type":"`+item+`"}}`, codexAnswer, codexDone))
			_, err := newCLIRuntime().provider("codex", bin, "").Complete(context.Background(), "s", "u")
			if !errors.Is(err, errLockdown) {
				t.Fatalf("want a lockdown failure, got %v", err)
			}
		})
	}
}

func TestCodexFailedTurnSurfacesItsMessage(t *testing.T) {
	bin := fakeCLI(t, "codex", emit(codexStart, codexTurn,
		`{"type":"error","message":"usage limit reached"}`, `{"type":"turn.failed","error":{"message":"usage limit reached"}}`)+"exit 1\n")
	_, err := newCLIRuntime().provider("codex", bin, "").Complete(context.Background(), "s", "u")
	if err == nil || !strings.Contains(err.Error(), "usage limit reached") {
		t.Fatalf("want the failure message, got %v", err)
	}
}

// Calls to one CLI never overlap: they share the user's plan.
func TestCallsToOneCLIRunOneAtATime(t *testing.T) {
	bin := fakeCLI(t, "claude", "echo start >> \"$here/log\"\nsleep 0.3\necho end >> \"$here/log\"\n"+emit(claudeInit, claudeAnswer, claudeResult))
	rt := newCLIRuntime()
	var wg sync.WaitGroup
	for range 3 {
		wg.Go(func() {
			if _, err := rt.provider("claude", bin, "").Complete(context.Background(), "s", "u"); err != nil {
				t.Error(err)
			}
		})
	}
	wg.Wait()
	if log := strings.Fields(recorded(t, bin, "log")); strings.Join(log, " ") != "start end start end start end" {
		t.Fatalf("runs overlapped: %v", log)
	}
}

// A cancelled call kills the CLI and anything it started.
func TestCancelKillsTheProcessGroup(t *testing.T) {
	bin := fakeCLI(t, "claude", "sleep 30 &\necho $! > \"$here/child\"\nwait\n")
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	start := time.Now()
	if _, err := newCLIRuntime().provider("claude", bin, "").Complete(ctx, "s", "u"); err == nil {
		t.Fatal("a timed-out call succeeded")
	}
	if time.Since(start) > 8*time.Second {
		t.Fatal("the call outlived its context")
	}
	pid, err := strconv.Atoi(strings.TrimSpace(recorded(t, bin, "child")))
	if err != nil {
		t.Fatal(err)
	}
	time.Sleep(100 * time.Millisecond)
	if syscall.Kill(pid, 0) == nil {
		syscall.Kill(pid, syscall.SIGKILL)
		t.Fatalf("child %d survived the cancel", pid)
	}
}

func TestOnlyExecutablesNamedAfterTheCLIAreAccepted(t *testing.T) {
	good := fakeCLI(t, "claude", "")
	notExec := filepath.Join(t.TempDir(), "claude")
	os.WriteFile(notExec, []byte("x"), 0o644)
	if err := CheckCLIPath("claude", good); err != nil {
		t.Fatalf("valid path refused: %v", err)
	}
	for _, p := range []string{"claude", "/bin/sh", notExec, filepath.Join(filepath.Dir(good), "missing")} {
		if CheckCLIPath("claude", p) == nil {
			t.Errorf("%s accepted", p)
		}
	}
	if CheckCLIPath("custom", good) == nil {
		t.Error("a non-CLI provider accepted a path")
	}
}

// containsRun reports whether want appears in args as consecutive elements.
func containsRun(args, want []string) bool {
	for i := 0; i+len(want) <= len(args); i++ {
		if slices.Equal(args[i:i+len(want)], want) {
			return true
		}
	}
	return false
}
