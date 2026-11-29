package contract

import (
	"strings"
	"testing"
)

func TestAgentStateAndDiscovery(t *testing.T) {
	t.Parallel()
	u := newUser(t, "discovery")
	state := func() any { return call(t, u, "GET", "/v1/agent/state", nil).expect(t, 200, "agent state").body }
	if v := state(); str(v, "agent", "autonomy") != "copilot" || get(v, "agent", "paused") != false {
		t.Fatalf("unexpected agent defaults: %v", v)
	}
	pause := func(paused bool) {
		call(t, u, "PATCH", "/v1/agent/paused", map[string]bool{"paused": paused}).expect(t, 200, "pause")
	}
	pause(true)
	if v := state(); str(v, "agent", "state") != "paused" || get(v, "agent", "current") != nil || get(v, "agent", "paused") != true {
		t.Fatalf("unexpected paused agent: %v", v)
	}
	call(t, u, "POST", "/v1/agent/discovery", nil).expect(t, 409, "discovery while paused")
	pause(false)
	v := call(t, u, "POST", "/v1/agent/discovery", nil).expect(t, 202, "discovery queued").body
	if str(v, "task", "kind") != "discovery" || str(v, "task", "id") == "" {
		t.Fatalf("unexpected discovery task: %v", v)
	}
}

func TestURLAddedJobsGetEvaluated(t *testing.T) {
	t.Parallel()
	u := newUser(t, "url-score")
	var ids []string
	for range 2 {
		v := call(t, u, "POST", "/v1/jobs", map[string]string{"url": "https://example.invalid/roles/" + randHex(t)}).expect(t, 201, "add job").body
		ids = append(ids, str(v, "application"))
	}
	waitFor(t, "both URL-added jobs scored by the fixture", func() (bool, any) {
		apps := list(call(t, u, "GET", "/v1/applications", nil).expect(t, 200, "application list").body, "applications")
		for _, id := range ids {
			card := find(apps, "id", id)
			if score, ok := get(card, "score").(float64); !ok || score < 65 || str(card, "status") != "shortlisted" {
				return false, apps
			}
		}
		return true, apps
	})
}

// A null policy is a legal stored value; pausing must still work, and the old visa_needed
// column (what PUT /v1/preferences writes) must rule out postings that offer no visa.
func TestPausePersistsOverNullPolicyAndVisaNeededSkips(t *testing.T) {
	t.Parallel()
	u := newUser(t, "null-policy")
	call(t, u, "PUT", "/v1/preferences", map[string]any{"policy": nil, "visa_needed": true}).expect(t, 204, "null policy")
	call(t, u, "PATCH", "/v1/agent/paused", map[string]bool{"paused": true}).expect(t, 200, "pause over null policy")
	if v := call(t, u, "GET", "/v1/agent/state", nil).expect(t, 200, "state").body; get(v, "agent", "paused") != true {
		t.Fatalf("pause not stored: %v", v)
	}
	if p := get(call(t, u, "GET", "/v1/preferences", nil).expect(t, 200, "prefs").body, "visa_needed"); p != true {
		t.Fatalf("pause clobbered preferences: %v", p)
	}
	app := seedApp(t, u, seedJob(t, u, "greenhouse", randHex(t), "Engineer", "Co", "https://jobs.example/"+randHex(t),
		"Build and run the platform; the fixture says this role offers no visa support."), "", "")
	enqueue(t, u, "evaluate:"+app)
	d := waitStatus(t, u, app, "skipped")
	if get(d, "score") != 20.0 {
		t.Fatalf("visa skip should cap the score: %v", d)
	}
}

func TestAddJobRejectsOversizeURL(t *testing.T) {
	t.Parallel()
	u := newUser(t, "long-url")
	call(t, u, "POST", "/v1/jobs", map[string]any{"url": "https://jobs.example/" + strings.Repeat("a", 2000)}).expect(t, 422, "oversize url")
}
