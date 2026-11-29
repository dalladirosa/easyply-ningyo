// Package ai is the model layer: one Complete call behind a Provider interface, the
// deterministic Fixture provider for development and tests, an OpenAI-compatible HTTP
// provider, per-user model choice (Agent Settings), and the routes that edit it.
package ai

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"regexp"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
)

// completionTimeout bounds one model call; a task's own deadline may cut it shorter.
const completionTimeout = 90 * time.Second

// maxResponse caps a provider reply.
const maxResponse = 4 << 20

type Usage struct {
	InputTokens  int
	OutputTokens int
}

type Completion struct {
	Text  string
	Usage Usage
	Model string
}

// Provider runs one completion; the caller owns prompt construction.
type Provider interface {
	Complete(ctx context.Context, system, user string) (Completion, error)
}

// Role is which job a call does: reading CVs and drafting answers (Primary) or the
// background scans that score jobs and sort mail (Scout).
type Role int

const (
	Primary Role = iota
	Scout
)

// Models picks the provider for a user's role.
type Models struct {
	db         *pgxpool.Pool
	box        *secret.Box
	fallback   Provider
	allowLocal bool
	cli        *cliRuntime
	// Default is the server-wide provider and model shown in Agent Settings.
	DefaultProvider, DefaultModel string
}

// NewModels builds the resolver. providerName/model/key are AI_PROVIDER/AI_MODEL/AI_API_KEY:
// "openai" calls OpenAI, "fixture" answers with canned data (development and tests only),
// and anything else ("none") has no server-wide model, so work that needs one fails until
// the user connects a provider. Canned answers must never reach a real profile.
func NewModels(db *pgxpool.Pool, box *secret.Box, providerName, model, key string, allowLocal bool) *Models {
	var fallback Provider = None{}
	switch providerName {
	case "openai":
		fallback = NewOpenAI("https://api.openai.com/v1", key, model, false)
	case "fixture":
		fallback = Fixture{}
	}
	return &Models{db: db, box: box, fallback: fallback, allowLocal: allowLocal, cli: newCLIRuntime(),
		DefaultProvider: providerName, DefaultModel: model}
}

// None is the server default when no model is configured: every call fails with a message
// the user can act on.
type None struct{}

func (None) Complete(context.Context, string, string) (Completion, error) {
	return Completion{}, apperr.Invalid("no model provider: connect one in Agent Settings")
}

// ForUser returns the model the user chose for role in Agent Settings (Scout falls back
// to Primary), else the server default.
func (m *Models) ForUser(ctx context.Context, user string, role Role) (Provider, error) {
	col := "primary_model"
	if role == Scout {
		col = "COALESCE(scout_model, primary_model)"
	}
	var pick *string
	err := m.db.QueryRow(ctx, `SELECT `+col+` FROM agent_settings WHERE user_id = $1`, user).Scan(&pick)
	if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		return nil, err
	}
	if pick == nil {
		return m.fallback, nil
	}
	// Model ids may contain '/' ("z-ai/glm-5"); provider names never do.
	provider, model, ok := strings.Cut(*pick, "/")
	if !ok {
		return m.fallback, nil
	}
	base, key, found, err := m.stored(ctx, user, provider)
	if err != nil {
		return nil, err
	}
	if !found {
		return m.fallback, nil
	}
	if IsCLI(provider) {
		// For a subscription provider, base_url holds the CLI's path.
		return m.cli.provider(provider, base, model), nil
	}
	return NewOpenAI(base, key, model, m.allowLocal), nil
}

// stored returns a connected provider's base URL and opened key.
func (m *Models) stored(ctx context.Context, user, provider string) (base, key string, found bool, err error) {
	var enc []byte
	err = m.db.QueryRow(ctx,
		`SELECT base_url, api_key_enc FROM agent_providers WHERE user_id = $1 AND provider = $2`,
		user, provider).Scan(&base, &enc)
	if errors.Is(err, pgx.ErrNoRows) {
		return "", "", false, nil
	}
	if err != nil {
		return "", "", false, err
	}
	plain, err := m.box.Open(enc)
	if err != nil {
		return "", "", false, err
	}
	return base, string(plain), true, nil
}

// ---------- fixture -----------------------------------------------------------

// Fixture answers each prompt family with fixed, schema-valid JSON, so development and
// tests never touch the network. Recognised by phrases in the system prompt.
type Fixture struct{}

func (Fixture) Complete(_ context.Context, system, user string) (Completion, error) {
	var text string
	switch {
	case strings.HasPrefix(system, "You tailor a CV"):
		text = fixtureCV(user)
	case strings.HasPrefix(system, "You check a tailored CV"):
		text = `{"unsupported":[]}`
	case strings.HasPrefix(system, "You distil a job seeker's own choices"):
		text = `{"notes":["Prefers small teams over large corporations.","Keep answers short and concrete."]}`
	case strings.Contains(system, "career facts"):
		text = fmt.Sprintf(`{"candidates":[
		  {"kind":"summary","text":"Fixture summary %d"},
		  {"kind":"skill","text":"Rust"},
		  {"kind":"skill","text":"Postgres"},
		  {"kind":"role","text":"Senior Engineer","role":{"org":"Fixture Co","title":"Senior Engineer","dates":"2020-2024"}},
		  {"kind":"bullet","text":"Shipped the fixture pipeline","role":{"org":"Fixture Co","title":"Senior Engineer","dates":"2020-2024"}}
		]}`, len(user)%97)
	case strings.Contains(system, "job posting"):
		text = `{"skills":["rust","postgres"],"seniority":"staff","salary":"$200k","location":"SF","remote":true,"visa":false,"exclusions":[]}`
	case strings.Contains(system, "0-100") || strings.Contains(system, "Score how well"):
		text = `{"score":72,"eligible":true,"reasons":["rust and postgres match the stack","staff seniority fits"]}`
	case strings.Contains(system, "Classify an email"):
		text = `{"intent":"interview_invitation","confidence":0.9,"company":"Fixture Co","role":"Senior Engineer","summary":"They want to schedule an interview."}`
	default:
		text = fmt.Sprintf("fixture(system=%db user=%db)", len(system), len(user))
	}
	return Completion{Text: text, Usage: Usage{InputTokens: (len(system) + len(user)) / 4, OutputTokens: 8}, Model: "fixture"}, nil
}

// fixtureCV cites every profile fact verbatim as an Experience line, meets one requirement
// with the first fact and leaves one as a gap.
func fixtureCV(user string) string {
	profile, _, _ := strings.Cut(user, "NEVER CLAIM")
	type line struct {
		Text    string  `json:"text"`
		FactIDs []int64 `json:"fact_ids"`
	}
	lines := []line{}
	for _, m := range fixtureFact.FindAllStringSubmatch(profile, -1) {
		id, _ := strconv.ParseInt(m[1], 10, 64)
		lines = append(lines, line{m[2], []int64{id}})
	}
	reqs := []line{{"Kubernetes in production", []int64{}}}
	if len(lines) > 0 {
		reqs = append(reqs, line{lines[0].Text, lines[0].FactIDs})
	}
	out, _ := json.Marshal(map[string]any{
		"requirements": reqs, "summary": []line{},
		"sections": []map[string]any{{"heading": "Experience", "lines": lines}},
	})
	return string(out)
}

var fixtureFact = regexp.MustCompile(`(?m)^\[(\d+)\] (.+)$`)

// ---------- OpenAI-compatible -------------------------------------------------

// OpenAI calls an OpenAI-compatible /chat/completions endpoint.
type OpenAI struct {
	base, key, model string
	http             *http.Client
}

// NewOpenAI builds a provider. Unless allowLocal, its client refuses to connect to
// loopback, private and link-local addresses, checked at dial time so DNS changes after
// the URL was saved cannot redirect calls inward; redirects are never followed.
func NewOpenAI(base, key, model string, allowLocal bool) *OpenAI {
	return &OpenAI{base: strings.TrimRight(base, "/"), key: key, model: model, http: Client(allowLocal, completionTimeout)}
}

func (o *OpenAI) Complete(ctx context.Context, system, user string) (Completion, error) {
	body, _ := json.Marshal(map[string]any{
		"model": o.model,
		"messages": []map[string]string{
			{"role": "system", "content": system},
			{"role": "user", "content": user},
		},
	})
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, o.base+"/chat/completions", bytes.NewReader(body))
	if err != nil {
		return Completion{}, err
	}
	req.Header.Set("Authorization", "Bearer "+o.key)
	req.Header.Set("Content-Type", "application/json")
	resp, err := o.http.Do(req)
	if err != nil {
		return Completion{}, apperr.UpstreamErr("provider request failed", err)
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, maxResponse))
	if err != nil {
		return Completion{}, apperr.UpstreamErr("provider response unreadable", err)
	}
	if resp.StatusCode/100 != 2 {
		// The upstream body may echo the prompt; keep only the status.
		return Completion{}, apperr.UpstreamErr("provider error", fmt.Errorf("status %d", resp.StatusCode))
	}
	var parsed struct {
		Choices []struct {
			Message struct {
				Content string `json:"content"`
			} `json:"message"`
		} `json:"choices"`
		Usage *struct {
			PromptTokens     int `json:"prompt_tokens"`
			CompletionTokens int `json:"completion_tokens"`
		} `json:"usage"`
	}
	if err := json.Unmarshal(raw, &parsed); err != nil {
		return Completion{}, apperr.UpstreamErr("bad provider response", err)
	}
	c := Completion{Model: o.model}
	if len(parsed.Choices) > 0 {
		c.Text = parsed.Choices[0].Message.Content
	}
	if parsed.Usage != nil {
		c.Usage = Usage{InputTokens: parsed.Usage.PromptTokens, OutputTokens: parsed.Usage.CompletionTokens}
	}
	return c, nil
}

// Client is an HTTP client for user-supplied endpoints: no redirects, a timeout, and
// unless allowLocal, no connections to internal addresses.
func Client(allowLocal bool, timeout time.Duration) *http.Client {
	dialer := &net.Dialer{Timeout: 10 * time.Second}
	if !allowLocal {
		dialer.Control = func(_, address string, _ syscall.RawConn) error {
			host, _, err := net.SplitHostPort(address)
			if err != nil {
				return err
			}
			if ip := net.ParseIP(host); ip == nil || IsInternal(ip) {
				return fmt.Errorf("refusing to connect to internal address %s", host)
			}
			return nil
		}
	}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.DialContext = dialer.DialContext
	transport.Proxy = nil
	return &http.Client{
		Timeout:   timeout,
		Transport: transport,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
}

var cgnat = net.IPNet{IP: net.IPv4(100, 64, 0, 0), Mask: net.CIDRMask(10, 32)}

// IsInternal reports loopback, private, link-local (cloud metadata), CGNAT, unique-local,
// broadcast and unspecified addresses, including IPv4-mapped IPv6 forms.
func IsInternal(ip net.IP) bool {
	if v4 := ip.To4(); v4 != nil {
		ip = v4
	}
	return ip.IsLoopback() || ip.IsPrivate() || ip.IsLinkLocalUnicast() || ip.IsLinkLocalMulticast() ||
		ip.IsUnspecified() || ip.Equal(net.IPv4bcast) || cgnat.Contains(ip)
}
