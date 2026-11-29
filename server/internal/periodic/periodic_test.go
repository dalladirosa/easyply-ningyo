package periodic

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

func TestDailyReportCountsLocalCalendarDay(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	user := storetest.User(t, db)
	m := maintenance{log: events.NewLog(db, events.NewBus())}
	const tz = "America/Los_Angeles"
	if _, err := db.Exec(ctx, `UPDATE users SET tz=$1 WHERE id=$2`, tz, user); err != nil {
		t.Fatal(err)
	}
	loc, err := time.LoadLocation(tz)
	if err != nil {
		t.Fatal(err)
	}
	year, month, day := time.Now().In(loc).Date()
	// These instants fall on different UTC dates but the same local date, across DST too.
	for _, hour := range []int{0, 23} {
		at := time.Date(year, month, day, hour, 15, 0, 0, loc)
		job, _, err := jobs.Upsert(ctx, db, user, jobs.Posting{Title: fmt.Sprint(hour), Source: "demo"})
		if err != nil {
			t.Fatal(err)
		}
		if _, err := db.Exec(ctx, `INSERT INTO applications(user_id,job_id,status,created_at,submitted_at) VALUES ($1,$2,'submitted',$3,$3)`, user, job, at); err != nil {
			t.Fatal(err)
		}
	}
	task := &work.Task{UserID: user}
	for range 2 {
		if err := m.dailyReport(ctx, task); err != nil {
			t.Fatal(err)
		}
	}
	var count int
	var body string
	if err := db.QueryRow(ctx, `SELECT count(*),max(body) FROM notifications WHERE user_id=$1 AND kind='daily_report'`, user).Scan(&count, &body); err != nil {
		t.Fatal(err)
	}
	if count != 1 || body != "2 discovered · 2 submitted · 0 approvals pending" {
		t.Fatalf("reports=%d body=%q", count, body)
	}
}

func TestFXRefreshLeavesOldRatesOnFailure(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	var calls atomic.Int32
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch calls.Add(1) {
		case 1:
			fmt.Fprint(w, `<Cube><Cube currency='JPY' rate='166'/><Cube currency='USD' rate='oops'/></Cube>`)
		default:
			fmt.Fprint(w, `<gesmes:Envelope xmlns:gesmes="http://www.gesmes.org/xml/2002-08-01"><Cube><Cube time="2026-11-28"><Cube currency="JPY" rate="170.5"/><Cube currency='USD' rate='1.11'/></Cube></Cube></gesmes:Envelope>`)
		}
	}))
	defer srv.Close()
	m := maintenance{log: events.NewLog(db, events.NewBus()), fxURL: srv.URL}
	if _, err := db.Exec(ctx, `INSERT INTO fx_rates(currency,rate,fetched_at) VALUES ('JPY',160,now()-interval '2 days')`); err != nil {
		t.Fatal(err)
	}
	if err := m.refreshFX(ctx, &work.Task{}); err == nil {
		t.Fatal("malformed rate accepted")
	}
	var rate float64
	if err := db.QueryRow(ctx, `SELECT rate FROM fx_rates WHERE currency='JPY'`).Scan(&rate); err != nil || rate != 160 {
		t.Fatalf("old rate %.2f: %v", rate, err)
	}
	for range 2 {
		if err := m.refreshFX(ctx, &work.Task{}); err != nil {
			t.Fatal(err)
		}
	}
	var count int
	if err := db.QueryRow(ctx, `SELECT max(rate),count(*) FROM fx_rates`).Scan(&rate, &count); err != nil || rate != 170.5 || count != 2 || calls.Load() != 2 {
		t.Fatalf("rates=%d max=%.2f calls=%d err=%v", count, rate, calls.Load(), err)
	}
}

func TestReminderAndRetentionRespectOwner(t *testing.T) {
	ctx := t.Context()
	db := storetest.New(t)
	user, other := storetest.User(t, db), storetest.User(t, db)
	m := maintenance{log: events.NewLog(db, events.NewBus())}
	for _, id := range []string{user, other} {
		if _, err := db.Exec(ctx, `INSERT INTO approvals(user_id,kind,question,expires_at) VALUES($1,'screening_answer','How soon?',now()+interval '5 hours')`, id); err != nil {
			t.Fatal(err)
		}
		if _, err := db.Exec(ctx, `INSERT INTO notifications(user_id,kind,created_at) VALUES ($1,'system',now()-interval '2 days')`, id); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := db.Exec(ctx, `INSERT INTO preferences(user_id,policy) VALUES($1,'{"retention_events_days":1}')`, user); err != nil {
		t.Fatal(err)
	}
	task := &work.Task{UserID: user}
	for range 2 {
		if err := m.deadlines(ctx, task); err != nil {
			t.Fatal(err)
		}
	}
	if err := m.retention(ctx, task); err != nil {
		t.Fatal(err)
	}
	var reminders, oldOthers, oldMine, events int
	if err := db.QueryRow(ctx, `SELECT count(*) FILTER(WHERE user_id=$1 AND kind='deadline_reminder'), count(*) FILTER(WHERE user_id=$2 AND kind='system'),count(*) FILTER(WHERE user_id=$1 AND kind='system'),(SELECT count(*) FROM events WHERE user_id=$1 AND kind='deadline.reminder') FROM notifications`, user, other).Scan(&reminders, &oldOthers, &oldMine, &events); err != nil {
		t.Fatal(err)
	}
	if reminders != 1 || oldOthers != 1 || oldMine != 0 || events != 1 {
		t.Fatalf("reminders=%d oldOthers=%d oldMine=%d events=%d", reminders, oldOthers, oldMine, events)
	}
}
