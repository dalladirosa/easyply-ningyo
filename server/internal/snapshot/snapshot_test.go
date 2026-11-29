package snapshot

import (
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
)

func TestSnapshotUsesLocalDaysAndPendingApprovals(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	user, other := storetest.User(t, db), storetest.User(t, db)
	exec := func(sql string, args ...any) {
		t.Helper()
		if _, err := db.Exec(ctx, sql, args...); err != nil {
			t.Fatal(err)
		}
	}
	exec(`UPDATE users SET tz='Pacific/Kiritimati' WHERE id=$1`, user)
	job, _, err := jobs.Upsert(ctx, db, user, jobs.Posting{Source: "manual", Title: "Engineer", Company: "Acme"})
	if err != nil {
		t.Fatal(err)
	}
	app, err := jobs.OpenApplication(ctx, db, user, job)
	if err != nil {
		t.Fatal(err)
	}
	exec(`UPDATE applications SET status='interview',submitted_at=(((now() AT TIME ZONE 'Pacific/Kiritimati')::date - 27) + time '00:01') AT TIME ZONE 'Pacific/Kiritimati' WHERE id=$1`, app)
	exec(`INSERT INTO approvals(user_id,application_id,kind,field,question,risk,answer_source) VALUES($1,$2,'screening_answer','visa','Sponsorship required?','legal','none')`, user, app)
	exec(`INSERT INTO approvals(user_id,kind) VALUES($1,'email_review')`, other)
	s, err := read(ctx, db, user)
	if err != nil {
		t.Fatal(err)
	}
	if s.Today.ApprovalsPending != 1 || len(s.Approvals) != 1 {
		t.Fatalf("pending: %d, %+v", s.Today.ApprovalsPending, s.Approvals)
	}
	gate := s.Approvals[0]
	if gate.Company != "Acme" || gate.Role != "Engineer" || gate.AllowedNextAction != "fill:"+app+":visa" || gate.Risk != "legal" {
		t.Fatalf("gate: %+v", gate)
	}
	if len(s.Pipeline.Momentum) != 28 || s.Pipeline.Momentum[0] != 1 || s.Pipeline.Sent != 1 || s.Pipeline.Responded != 1 {
		t.Fatalf("pipeline: %+v", s.Pipeline)
	}
}
