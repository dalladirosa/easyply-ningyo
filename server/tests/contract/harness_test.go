// Package contract is the server's black-box suite: every check goes through HTTP or SSE.
// Setup that the API has no route for (users, discovered jobs, queued work) is seeded with
// SQL into the server's own Postgres schema.
//
// Run through scripts/contract-test.sh, which starts a server on a throwaway database with
// the deterministic `fixture` AI provider. Environment:
//
//	CONTRACT_BASE_URL      server under test, e.g. http://127.0.0.1:18181
//	CONTRACT_DATABASE_URL  the same database the server uses
package contract

import (
	"bufio"
	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"
)

// workerWait bounds how long a test waits for the server's own worker loop to finish queued
// work (workers wake on enqueue; the model calls behind them use the instant fixture).
const workerWait = 30 * time.Second

var (
	baseURL  string
	poolOnce sync.Once
	pool     *pgxpool.Pool
	poolErr  error
	client   = &http.Client{Timeout: 30 * time.Second}
)

func TestMain(m *testing.M) {
	baseURL = strings.TrimRight(os.Getenv("CONTRACT_BASE_URL"), "/")
	if baseURL == "" || os.Getenv("CONTRACT_DATABASE_URL") == "" {
		fmt.Fprintln(os.Stderr, "contract: set CONTRACT_BASE_URL and CONTRACT_DATABASE_URL (see scripts/contract-test.sh)")
		os.Exit(2)
	}
	contract, err := newContractTransport()
	if err != nil {
		fmt.Fprintln(os.Stderr, "contract: load OpenAPI:", err)
		os.Exit(2)
	}
	client.Transport = contract
	code := m.Run()
	if !contract.report() {
		code = 1
	}
	if pool != nil {
		pool.Close()
	}
	os.Exit(code)
}

func db(t *testing.T) *pgxpool.Pool {
	t.Helper()
	poolOnce.Do(func() {
		pool, poolErr = pgxpool.New(context.Background(), os.Getenv("CONTRACT_DATABASE_URL"))
	})
	if poolErr != nil {
		t.Fatalf("connect to contract database: %v", poolErr)
	}
	return pool
}

func exec(t *testing.T, sql string, args ...any) {
	t.Helper()
	if _, err := db(t).Exec(context.Background(), sql, args...); err != nil {
		t.Fatalf("seed %q: %v", sql, err)
	}
}

func scalar[T any](t *testing.T, sql string, args ...any) T {
	t.Helper()
	var v T
	if err := db(t).QueryRow(context.Background(), sql, args...).Scan(&v); err != nil {
		t.Fatalf("query %q: %v", sql, err)
	}
	return v
}

// user is one seeded account with a working bearer token.
type user struct {
	id    string
	token string
}

// newUser seeds a user and a token the way `career-server create-user` stores them:
// the token's SHA-256 hex digest, never the token itself.
func newUser(t *testing.T, tag string) user {
	t.Helper()
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		t.Fatal(err)
	}
	token := "ci_" + base64.RawURLEncoding.EncodeToString(raw)
	sum := sha256.Sum256([]byte(token))
	id := scalar[string](t,
		"INSERT INTO users (email) VALUES ($1) RETURNING id::text",
		fmt.Sprintf("%s+%s@contract.test", tag, randHex(t)))
	exec(t, "INSERT INTO api_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '1 day')",
		id, hex.EncodeToString(sum[:]))
	return user{id: id, token: token}
}

func randHex(t *testing.T) string {
	t.Helper()
	b := make([]byte, 6)
	if _, err := rand.Read(b); err != nil {
		t.Fatal(err)
	}
	return hex.EncodeToString(b)
}

// seedJob inserts a discovered posting, as a source adapter would, and returns its id.
func seedJob(t *testing.T, u user, source, externalID, title, company, url, description string) string {
	t.Helper()
	return scalar[string](t,
		`INSERT INTO jobs (user_id, source, external_id, title, company, url, description, match_key)
		 VALUES ($1, $2, NULLIF($3, ''), $4, $5, $6, $7, $6) RETURNING id::text`,
		u.id, source, externalID, title, company, url, description)
}

// seedApp opens an application on a job with the given status ("" keeps the default).
func seedApp(t *testing.T, u user, job, status, notes string) string {
	t.Helper()
	return scalar[string](t,
		`INSERT INTO applications (user_id, job_id, status, notes)
		 VALUES ($1, $2, COALESCE(NULLIF($3, ''), 'discovered'), $4) RETURNING id::text`,
		u.id, job, status, notes)
}

// enqueue queues work for the server's own worker loop, as discovery would.
func enqueue(t *testing.T, u user, kind string) {
	t.Helper()
	exec(t, `INSERT INTO task_queue (user_id, kind) VALUES ($1, $2)
	         ON CONFLICT (user_id, kind) WHERE status = 'pending' DO NOTHING`, u.id, kind)
}

// response is one decoded API reply; body is nil when it was empty or not JSON.
type response struct {
	status int
	body   any
	raw    []byte
}

func call(t *testing.T, u user, method, path string, body any) response {
	t.Helper()
	var reader io.Reader
	if body != nil {
		buf, err := json.Marshal(body)
		if err != nil {
			t.Fatal(err)
		}
		reader = bytes.NewReader(buf)
	}
	req, err := http.NewRequest(method, baseURL+path, reader)
	if err != nil {
		t.Fatal(err)
	}
	if u.token != "" {
		req.Header.Set("Authorization", "Bearer "+u.token)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := client.Do(req)
	if err != nil {
		t.Fatalf("%s %s: %v", method, path, err)
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(resp.Body)
	if err != nil {
		t.Fatalf("%s %s: read body: %v", method, path, err)
	}
	r := response{status: resp.StatusCode, raw: raw}
	_ = json.Unmarshal(raw, &r.body)
	return r
}

// expect fails unless the reply has `want` status, printing the body for diagnosis.
func (r response) expect(t *testing.T, want int, what string) response {
	t.Helper()
	if r.status != want {
		t.Fatalf("%s: status %d, want %d; body: %s", what, r.status, want, r.raw)
	}
	return r
}

// get walks a decoded JSON value by object keys and array indexes: get(v, "a", 0, "b").
func get(v any, path ...any) any {
	for _, step := range path {
		switch s := step.(type) {
		case string:
			m, ok := v.(map[string]any)
			if !ok {
				return nil
			}
			v = m[s]
		case int:
			a, ok := v.([]any)
			if !ok || s < 0 || s >= len(a) {
				return nil
			}
			v = a[s]
		}
	}
	return v
}

func str(v any, path ...any) string {
	s, _ := get(v, path...).(string)
	return s
}

func list(v any, path ...any) []any {
	a, _ := get(v, path...).([]any)
	return a
}

// waitFor polls `probe` until it reports done or `workerWait` passes, then returns the
// last probe value for the failure message.
func waitFor(t *testing.T, what string, probe func() (done bool, last any)) {
	t.Helper()
	deadline := time.Now().Add(workerWait)
	var last any
	for time.Now().Before(deadline) {
		var done bool
		if done, last = probe(); done {
			return
		}
		time.Sleep(500 * time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s; last: %v", what, last)
}

// waitStatus waits until GET /v1/applications/{app} reports one of `want`, and returns it.
func waitStatus(t *testing.T, u user, app string, want ...string) any {
	t.Helper()
	var detail any
	waitFor(t, fmt.Sprintf("application %s to reach %v", app, want), func() (bool, any) {
		r := call(t, u, "GET", "/v1/applications/"+app, nil)
		detail = r.body
		for _, w := range want {
			if r.status == 200 && str(r.body, "status") == w {
				return true, str(r.body, "status")
			}
		}
		return false, string(r.raw)
	})
	return detail
}

// sseEvent is one frame of GET /v1/events.
type sseEvent struct {
	id   string
	data map[string]any
}

// replayEvents opens the SSE feed after `lastID` and collects frames until `enough` says
// stop or `wait` passes. Replay is the feed's back-fill; live frames count too.
func replayEvents(t *testing.T, u user, lastID string, wait time.Duration, enough func([]sseEvent) bool) []sseEvent {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), wait)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, "GET", baseURL+"/v1/events", nil)
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("Authorization", "Bearer "+u.token)
	req.Header.Set("Accept", "text/event-stream")
	if lastID != "" {
		req.Header.Set("Last-Event-ID", lastID)
	}
	resp, err := (&http.Client{Transport: client.Transport}).Do(req)
	if err != nil {
		t.Fatalf("open SSE: %v", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 || !strings.HasPrefix(resp.Header.Get("Content-Type"), "text/event-stream") {
		t.Fatalf("SSE: status %d, content-type %q", resp.StatusCode, resp.Header.Get("Content-Type"))
	}
	var got []sseEvent
	var cur sseEvent
	scanner := bufio.NewScanner(resp.Body)
	for scanner.Scan() {
		line := scanner.Text()
		switch {
		case line == "":
			if cur.data != nil {
				got = append(got, cur)
				if enough(got) {
					return got
				}
			}
			cur = sseEvent{}
		case strings.HasPrefix(line, "id:"):
			cur.id = strings.TrimSpace(strings.TrimPrefix(line, "id:"))
		case strings.HasPrefix(line, "data:"):
			_ = json.Unmarshal([]byte(strings.TrimSpace(strings.TrimPrefix(line, "data:"))), &cur.data)
		}
	}
	return got
}
