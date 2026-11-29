package ai

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"slices"
	"sort"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// CommandCodeBaseURL is Command Code's OpenAI-compatible gateway.
const CommandCodeBaseURL = "https://api.commandcode.ai/provider/v1"

// providers are the names Agent Settings connects: two API gateways, and two subscription
// CLIs (see cli.go) whose base_url is the CLI's path and which store no key.
var providers = []string{"commandcode", "custom", "claude", "codex"}

const (
	keyMaxChars        = 4096
	modelMaxChars      = 200
	pinnedMax          = 50
	voiceNameMaxChars  = 60
	voiceGuideMaxChars = 600
	testTimeout        = 10 * time.Second
)

// Register mounts the Agent Settings routes.
func (m *Models) Register(rt *httpx.Router) {
	rt.Authed("GET /v1/agent/settings", m.getSettings)
	rt.Authed("PUT /v1/agent/settings", m.putSettings)
	rt.Authed("PUT /v1/agent/providers/{provider}", m.putProvider)
	rt.Authed("DELETE /v1/agent/providers/{provider}", m.deleteProvider)
	rt.Authed("POST /v1/agent/providers/{provider}/test", m.testProvider)
}

func known(provider string) error {
	if !slices.Contains(providers, provider) {
		return apperr.Invalid("provider must be one of %s", strings.Join(providers, ", "))
	}
	return nil
}

// CheckBaseURL accepts an https URL on a public address (http and private addresses too
// when allowLocal) and returns it without a trailing slash.
func CheckBaseURL(ctx context.Context, raw string, allowLocal bool) (string, error) {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || u.Host == "" || (u.Scheme != "http" && u.Scheme != "https") {
		return "", apperr.Invalid("base URL must be a full http(s) URL")
	}
	if u.Scheme != "https" && !allowLocal {
		return "", apperr.Invalid("base URL must use https")
	}
	if u.User != nil {
		return "", apperr.Invalid("put the key in the API key field, not the URL")
	}
	if !allowLocal {
		addrs, err := net.DefaultResolver.LookupIPAddr(ctx, u.Hostname())
		if err != nil || len(addrs) == 0 {
			return "", apperr.Invalid("could not resolve the base URL's host")
		}
		for _, a := range addrs {
			if IsInternal(a.IP) {
				return "", apperr.Invalid("private-network addresses are not allowed for model providers")
			}
		}
	}
	return strings.TrimRight(u.String(), "/"), nil
}

// checkModelRef requires "provider/model" naming a provider the user connected.
func (m *Models) checkModelRef(ctx context.Context, user, ref string) error {
	provider, model, ok := strings.Cut(ref, "/")
	if !ok || provider == "" || strings.TrimSpace(model) == "" {
		return apperr.Invalid("model must look like provider/model")
	}
	if utf8.RuneCountInString(ref) > modelMaxChars {
		return apperr.Invalid("model name is too long")
	}
	var one int
	err := m.db.QueryRow(ctx, `SELECT 1 FROM agent_providers WHERE user_id = $1 AND provider = $2`, user, provider).Scan(&one)
	if errors.Is(err, pgx.ErrNoRows) {
		return apperr.Invalid("connect %s before choosing %s", provider, model)
	}
	return err
}

type providerView struct {
	Provider  string          `json:"provider"`
	BaseURL   string          `json:"base_url"`
	KeyHint   string          `json:"key_hint"`
	Models    json.RawMessage `json:"models"`
	UpdatedAt time.Time       `json:"updated_at"`
}

// GET /v1/agent/settings: chosen models, voice, connected providers (never their keys).
func (m *Models) getSettings(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	var primary, scout *string
	var voiceName, voiceGuide string
	err := m.db.QueryRow(ctx,
		`SELECT primary_model, scout_model, voice_name, voice_guide FROM agent_settings WHERE user_id = $1`, u.ID).
		Scan(&primary, &scout, &voiceName, &voiceGuide)
	if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		return err
	}
	rows, err := m.db.Query(ctx,
		`SELECT provider, base_url, key_hint, models, updated_at FROM agent_providers WHERE user_id = $1 ORDER BY provider`, u.ID)
	if err != nil {
		return err
	}
	list, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (providerView, error) {
		var p providerView
		err := row.Scan(&p.Provider, &p.BaseURL, &p.KeyHint, &p.Models, &p.UpdatedAt)
		return p, err
	})
	if err != nil {
		return err
	}
	if list == nil {
		list = []providerView{}
	}
	httpx.WriteJSON(w, http.StatusOK, map[string]any{
		"primary":     primary,
		"scout":       scout,
		"voice":       map[string]string{"name": voiceName, "guide": voiceGuide},
		"providers":   list,
		"default":     map[string]string{"provider": m.DefaultProvider, "model": m.DefaultModel},
		"allow_local": m.allowLocal,
	})
	return nil
}

// PUT /v1/agent/settings {primary?, scout?, voice_name, voice_guide}: replaces all four.
func (m *Models) putSettings(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body struct {
		Primary    *string `json:"primary"`
		Scout      *string `json:"scout"`
		VoiceName  string  `json:"voice_name"`
		VoiceGuide string  `json:"voice_guide"`
	}
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	norm := func(s *string) *string {
		if s == nil {
			return nil
		}
		t := strings.TrimSpace(*s)
		if t == "" {
			return nil
		}
		return &t
	}
	primary, scout := norm(body.Primary), norm(body.Scout)
	for _, ref := range []*string{primary, scout} {
		if ref != nil {
			if err := m.checkModelRef(r.Context(), u.ID, *ref); err != nil {
				return err
			}
		}
	}
	name, guide := strings.TrimSpace(body.VoiceName), strings.TrimSpace(body.VoiceGuide)
	if utf8.RuneCountInString(name) > voiceNameMaxChars || utf8.RuneCountInString(guide) > voiceGuideMaxChars {
		return apperr.Invalid("voice name is limited to %d and guidance to %d characters", voiceNameMaxChars, voiceGuideMaxChars)
	}
	_, err := m.db.Exec(r.Context(),
		`INSERT INTO agent_settings (user_id, primary_model, scout_model, voice_name, voice_guide) VALUES ($1,$2,$3,$4,$5)
		 ON CONFLICT (user_id) DO UPDATE SET primary_model = $2, scout_model = $3, voice_name = $4, voice_guide = $5, updated_at = now()`,
		u.ID, primary, scout, name, guide)
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

type providerBody struct {
	BaseURL *string  `json:"base_url"`
	APIKey  *string  `json:"api_key"`
	Models  []string `json:"models"`
}

// resolve returns the base URL and key for a save or test: the body's, else the stored one.
// A subscription CLI has a path instead of a URL (found automatically when not given) and
// no key.
func (m *Models) resolve(ctx context.Context, user, provider string, body providerBody) (string, string, error) {
	savedBase, savedKey, found, err := m.stored(ctx, user, provider)
	if err != nil {
		return "", "", err
	}
	if IsCLI(provider) {
		switch {
		case body.BaseURL != nil && strings.TrimSpace(*body.BaseURL) != "":
			path := strings.TrimSpace(*body.BaseURL)
			return path, "", CheckCLIPath(provider, path)
		case found && CheckCLIPath(provider, savedBase) == nil:
			return savedBase, "", nil
		}
		path, err := FindCLI(provider)
		return path, "", err
	}
	base := CommandCodeBaseURL
	if provider != "commandcode" {
		switch {
		case body.BaseURL != nil && strings.TrimSpace(*body.BaseURL) != "":
			if base, err = CheckBaseURL(ctx, *body.BaseURL, m.allowLocal); err != nil {
				return "", "", err
			}
		case found:
			base = savedBase
		default:
			return "", "", apperr.Invalid("a base URL is required")
		}
	}
	var key string
	switch {
	case body.APIKey != nil && strings.TrimSpace(*body.APIKey) != "":
		key = strings.TrimSpace(*body.APIKey)
		if utf8.RuneCountInString(key) > keyMaxChars {
			return "", "", apperr.Invalid("API key is too long")
		}
	case found:
		key = savedKey
	default:
		return "", "", apperr.Invalid("an API key is required")
	}
	return base, key, nil
}

// PUT /v1/agent/providers/{provider}: connect or update; the key is sealed, only its last
// four characters are kept readable.
func (m *Models) putProvider(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	provider := r.PathValue("provider")
	if err := known(provider); err != nil {
		return err
	}
	var body providerBody
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if len(body.Models) > pinnedMax || slices.ContainsFunc(body.Models, func(s string) bool {
		return strings.TrimSpace(s) == "" || utf8.RuneCountInString(s) > modelMaxChars
	}) {
		return apperr.Invalid("pin at most %d non-empty model ids", pinnedMax)
	}
	base, key, err := m.resolve(r.Context(), u.ID, provider, body)
	if err != nil {
		return err
	}
	runes := []rune(key)
	hint := string(runes[max(len(runes)-4, 0):])
	models := body.Models
	if models == nil {
		models = []string{}
	}
	pinned, _ := json.Marshal(models)
	_, err = m.db.Exec(r.Context(),
		`INSERT INTO agent_providers (user_id, provider, base_url, api_key_enc, key_hint, models) VALUES ($1,$2,$3,$4,$5,$6)
		 ON CONFLICT (user_id, provider) DO UPDATE SET base_url = $3, api_key_enc = $4, key_hint = $5, models = $6, updated_at = now()`,
		u.ID, provider, base, m.box.Seal([]byte(key)), hint, pinned)
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

// DELETE /v1/agent/providers/{provider}: also clears model choices that used it.
func (m *Models) deleteProvider(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	provider := r.PathValue("provider")
	if err := known(provider); err != nil {
		return err
	}
	err := store.InTx(r.Context(), m.db, func(tx pgx.Tx) error {
		if _, err := tx.Exec(r.Context(), `DELETE FROM agent_providers WHERE user_id = $1 AND provider = $2`, u.ID, provider); err != nil {
			return err
		}
		_, err := tx.Exec(r.Context(),
			`UPDATE agent_settings SET
			   primary_model = CASE WHEN primary_model LIKE $2 THEN NULL ELSE primary_model END,
			   scout_model = CASE WHEN scout_model LIKE $2 THEN NULL ELSE scout_model END,
			   updated_at = now() WHERE user_id = $1`, u.ID, provider+"/%")
		return err
	})
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

// POST /v1/agent/providers/{provider}/test: lists the provider's models with the given
// (or stored) key, and how long that took.
func (m *Models) testProvider(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	provider := r.PathValue("provider")
	if err := known(provider); err != nil {
		return err
	}
	var body providerBody
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	base, key, err := m.resolve(r.Context(), u.ID, provider, body)
	if err != nil {
		return err
	}
	if IsCLI(provider) {
		return m.testCLI(w, r, provider, base)
	}
	req, err := http.NewRequestWithContext(r.Context(), http.MethodGet, base+"/models", nil)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+key)
	started := time.Now()
	resp, err := Client(m.allowLocal, testTimeout).Do(req)
	if err != nil {
		return apperr.UpstreamErr("could not reach the provider", err)
	}
	defer resp.Body.Close()
	latency := time.Since(started).Milliseconds()
	if resp.StatusCode/100 != 2 {
		return apperr.UpstreamErr("provider error", fmt.Errorf("provider answered %d", resp.StatusCode))
	}
	var list struct {
		Data []struct {
			ID string `json:"id"`
		} `json:"data"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(nil, resp.Body, maxResponse)).Decode(&list); err != nil {
		return apperr.UpstreamErr("provider sent no model list", err)
	}
	models := make([]string, 0, len(list.Data))
	for _, d := range list.Data {
		if d.ID != "" {
			models = append(models, d.ID)
		}
	}
	sort.Strings(models)
	httpx.WriteJSON(w, http.StatusOK, map[string]any{"latency_ms": latency, "models": models})
	return nil
}

// testCLI checks a subscription CLI end to end: it is signed in, and one locked-down run
// answers. The run is a real request against the user's plan, and it exercises the same
// lockdown checks as every agent call.
func (m *Models) testCLI(w http.ResponseWriter, r *http.Request, provider, bin string) error {
	if err := cliSignedIn(r.Context(), provider, bin); err != nil {
		return err
	}
	model := "default"
	if provider == "claude" {
		model = "haiku" // the cheapest check against the user's plan
	}
	started := time.Now()
	if _, err := m.cli.provider(provider, bin, model).Complete(r.Context(),
		"Answer with the single word OK.", "Connection check."); err != nil {
		return err
	}
	httpx.WriteJSON(w, http.StatusOK, map[string]any{
		"latency_ms": time.Since(started).Milliseconds(), "models": cliModels(provider)})
	return nil
}

// Voice is the user's writing voice for drafted answers ("Name: guidance"), or "".
func (m *Models) Voice(ctx context.Context, q store.Querier, user string) (string, error) {
	var name, guide string
	err := q.QueryRow(ctx, `SELECT voice_name, voice_guide FROM agent_settings WHERE user_id = $1`, user).Scan(&name, &guide)
	if errors.Is(err, pgx.ErrNoRows) {
		return "", nil
	}
	if err != nil {
		return "", err
	}
	guide = strings.TrimSpace(guide)
	if guide == "" {
		return "", nil
	}
	if n := strings.TrimSpace(name); n != "" {
		return n + ": " + guide, nil
	}
	return guide, nil
}
