package contract

import (
	"os"
	"path/filepath"
	"slices"
	"testing"
)

// fakeClaude is a stand-in for the Claude Code CLI: signed in, no tools, and every answer
// is a one-skill extraction. The real CLI is covered by internal/ai's live test.
const fakeClaude = `#!/bin/sh
if [ "$1" = "auth" ]; then echo '{"loggedIn":true}'; exit 0; fi
cat > /dev/null
echo '{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}'
echo '{"type":"assistant","message":{"model":"claude-fake","content":[{"type":"text"}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"{\"candidates\":[{\"kind\":\"skill\",\"text\":\"Subscription skill\"}]}"}'
`

// A subscription provider connects without a key, passes its test, and serves the agent:
// a CV import extracts through it.
func TestSubscriptionProviderServesTheAgent(t *testing.T) {
	t.Parallel()
	u := newUser(t, "subscription")
	bin := filepath.Join(t.TempDir(), "claude")
	if err := os.WriteFile(bin, []byte(fakeClaude), 0o755); err != nil {
		t.Fatal(err)
	}

	call(t, u, "PUT", "/v1/agent/providers/claude", map[string]any{"base_url": "claude"}).expect(t, 422, "relative CLI path")
	call(t, u, "PUT", "/v1/agent/providers/claude", map[string]any{"base_url": "/bin/sh"}).expect(t, 422, "a program not named claude")

	test := call(t, u, "POST", "/v1/agent/providers/claude/test", map[string]any{"base_url": bin}).expect(t, 200, "test").body
	if !slices.Contains(list(test, "models"), any("sonnet")) {
		t.Fatalf("test result: %v", test)
	}
	call(t, u, "PUT", "/v1/agent/providers/claude", map[string]any{"base_url": bin, "models": []string{"sonnet"}}).expect(t, 204, "connect")
	settings := call(t, u, "GET", "/v1/agent/settings", nil).expect(t, 200, "settings").body
	p := find(list(settings, "providers"), "provider", "claude")
	if str(p, "base_url") != bin || str(p, "key_hint") != "" {
		t.Fatalf("connected provider: %v", p)
	}
	call(t, u, "PUT", "/v1/agent/settings", map[string]any{"primary": "claude/sonnet"}).expect(t, 204, "choose claude")

	doc := str(upload(t, u, "cv.txt", "text/plain", []byte("Jane Doe, engineer "+randHex(t))).expect(t, 201, "upload").body, "document", "id")
	importDoc(t, u, doc)
	facts := list(call(t, u, "GET", "/v1/profile/facts", nil).expect(t, 200, "facts").body, "facts")
	if find(facts, "text", "Subscription skill") == nil {
		t.Fatalf("the import did not go through the subscription provider: %v", facts)
	}
}

// fakeCodex stands in for the Codex CLI: signed in, messages only, and every answer is a
// strong fit score.
const fakeCodex = `#!/bin/sh
if [ "$1" = "login" ]; then echo 'Logged in using ChatGPT'; exit 0; fi
cat > /dev/null
echo '{"type":"thread.started"}'
echo '{"type":"turn.started"}'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"{\"score\":88,\"eligible\":true,\"reasons\":[\"scored by codex\"]}"}}'
echo '{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":5}}'
`

// Several subscriptions connect side by side, and each role uses the model chosen for it:
// the CV import (primary) runs on Claude while job scoring (scout) runs on ChatGPT.
func TestEachRoleUsesItsChosenConnection(t *testing.T) {
	t.Parallel()
	u := newUser(t, "multi")
	dir := t.TempDir()
	claude, codex := filepath.Join(dir, "claude"), filepath.Join(t.TempDir(), "codex")
	for path, script := range map[string]string{claude: fakeClaude, codex: fakeCodex} {
		if err := os.WriteFile(path, []byte(script), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	call(t, u, "PUT", "/v1/agent/providers/claude", map[string]any{"base_url": claude, "models": []string{"sonnet"}}).expect(t, 204, "connect claude")
	call(t, u, "PUT", "/v1/agent/providers/codex", map[string]any{"base_url": codex, "models": []string{"gpt-6.2-sol"}}).expect(t, 204, "connect codex")
	if n := len(list(call(t, u, "GET", "/v1/agent/settings", nil).expect(t, 200, "settings").body, "providers")); n != 2 {
		t.Fatalf("%d providers connected, want both", n)
	}
	call(t, u, "PUT", "/v1/agent/settings", map[string]any{"primary": "claude/sonnet", "scout": "codex/gpt-6.2-sol"}).expect(t, 204, "route")

	doc := str(upload(t, u, "cv.txt", "text/plain", []byte("Jane Doe "+randHex(t))).expect(t, 201, "upload").body, "document", "id")
	importDoc(t, u, doc)
	if find(list(call(t, u, "GET", "/v1/profile/facts", nil).body, "facts"), "text", "Subscription skill") == nil {
		t.Fatal("the primary role did not run on Claude")
	}

	app := seedApp(t, u, seedJob(t, u, "greenhouse", randHex(t), "Platform Engineer", "Acme", "https://boards.example/"+randHex(t), "Short."), "", "")
	enqueue(t, u, "evaluate:"+app)
	detail := waitStatus(t, u, app, "shortlisted")
	if !slices.Contains(list(detail, "reasons"), any("scored by codex")) {
		t.Fatalf("the scout role did not run on ChatGPT: %v", list(detail, "reasons"))
	}
}
