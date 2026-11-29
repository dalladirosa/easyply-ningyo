package snapshot

import (
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
)

func TestDescribe(t *testing.T) {
	for _, c := range []struct {
		kind, payload, company, title, want string
	}{
		{"application.updated", `{"status":"interview"}`, "Acme", "Engineer", "Acme · Engineer → Interview"},
		{"application.updated", `{"status":"submitted"}`, "", "", "An application → Applied"},
		{"application.updated", `{"status":"rejected","via":"email"}`, "Acme", "", "Acme replied: Rejected"},
		{"application.updated", `{"status":"prepared","title":"Designer","company":"BigCo"}`, "", "", "BigCo · Designer → Prepared"},
		{"application.updated", `{"status":"submitted","message":"Logged Acme · Engineer"}`, "Acme", "Engineer", "Logged Acme · Engineer"},
		{"application.updated", `{"status":"mystery"}`, "Acme", "", "Acme updated"},
		{"agent.paused", `{"paused":false}`, "", "", "Agent resumed"},
		{"agent.paused", `{"paused":true}`, "", "", "Agent paused"},
		{"discovery.finished", `{"new":1,"discovered":4,"sources":2}`, "", "", "Job sweep done: 1 new role"},
		{"discovery.finished", `{"new":3}`, "", "", "Job sweep done: 3 new roles"},
		{"notification", `{"title":"Interview tomorrow"}`, "", "", "Interview tomorrow"},
		{"job.closed", `null`, "", "", "Job closed"},
		{"some_new.kind", `not json`, "", "", "Some new kind"},
	} {
		if got := describe(c.kind, []byte(c.payload), c.company, c.title); got != c.want {
			t.Errorf("describe(%s, %s) = %q, want %q", c.kind, c.payload, got, c.want)
		}
	}
}

// Stage moves recorded without a message read with the job's company and title, and never
// with another user's job.
func TestActivityNamesTheJob(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	user, other := storetest.User(t, db), storetest.User(t, db)
	job, _, err := jobs.Upsert(ctx, db, other, jobs.Posting{Source: "manual", Title: "Engineer", Company: "Acme"})
	if err != nil {
		t.Fatal(err)
	}
	app, err := jobs.OpenApplication(ctx, db, other, job)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := events.Append(ctx, db, other, "application.updated", "application", app, map[string]string{"status": "interview"}); err != nil {
		t.Fatal(err)
	}
	// The same application id under another user names nothing.
	if _, err := events.Append(ctx, db, user, "application.updated", "application", app, map[string]string{"status": "offer"}); err != nil {
		t.Fatal(err)
	}
	mine, err := activity(ctx, db, other)
	if err != nil || len(mine) != 1 || mine[0].Message != "Acme · Engineer → Interview" {
		t.Fatalf("owner activity %+v, err %v", mine, err)
	}
	theirs, err := activity(ctx, db, user)
	if err != nil || len(theirs) != 1 || theirs[0].Message != "An application → Offer" {
		t.Fatalf("other user's activity %+v, err %v", theirs, err)
	}
}
