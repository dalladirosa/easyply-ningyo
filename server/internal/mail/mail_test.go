package mail

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/config"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/mail/gmail"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

func testMailbox(t *testing.T) (*Service, string) {
	t.Helper()
	db := storetest.New(t)
	box, err := secret.NewBox(base64.StdEncoding.EncodeToString(make([]byte, 32)))
	if err != nil {
		t.Fatal(err)
	}
	cfg := config.Config{GoogleClientID: "cid", GoogleClientSecret: "secret", PublicURL: "https://app"}
	return &Service{Events: events.NewLog(db, events.NewBus()), Queue: work.NewQueue(db), Models: ai.NewModels(db, box, "fixture", "", "", false), Box: box, Google: gmail.New(cfg.GoogleClientID, cfg.GoogleClientSecret, cfg.PublicURL), Config: cfg}, storetest.User(t, db)
}

func TestOAuthCallbackChecksStateAndPKCE(t *testing.T) {
	s, user := testMailbox(t)
	r := httptest.NewRequest("POST", "/v1/integrations/gmail/ticket", nil)
	w := httptest.NewRecorder()
	if err := s.ticket(w, r, httpx.User{ID: user}); err != nil {
		t.Fatal(err)
	}
	var issued struct{ URL string }
	if err := json.Unmarshal(w.Body.Bytes(), &issued); err != nil {
		t.Fatal(err)
	}
	start := httptest.NewRequest("GET", issued.URL, nil)
	w = httptest.NewRecorder()
	if err := s.start(w, start); err != nil {
		t.Fatal(err)
	}
	redirect, err := url.Parse(w.Header().Get("Location"))
	if err != nil {
		t.Fatal(err)
	}
	state, challenge := redirect.Query().Get("state"), redirect.Query().Get("code_challenge")
	if state == "" || challenge == "" {
		t.Fatal("missing state or challenge")
	}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/token":
			verifier := r.FormValue("code_verifier")
			sum := sha256.Sum256([]byte(verifier))
			if challenge != base64.RawURLEncoding.EncodeToString(sum[:]) || r.FormValue("code") != "authcode" || r.FormValue("grant_type") != "authorization_code" {
				t.Error("invalid code exchange")
			}
			fmt.Fprint(w, `{"access_token":"access","refresh_token":"refresh","expires_in":3600}`)
		case "/userinfo":
			if r.Header.Get("Authorization") != "Bearer access" {
				t.Error("missing access token")
			}
			fmt.Fprint(w, `{"email":"connected@example.org"}`)
		default:
			http.NotFound(w, r)
		}
	}))
	defer srv.Close()
	s.Google.TokenURL = srv.URL + "/token"
	s.Google.UserInfoURL = srv.URL + "/userinfo"
	callback := func(state string, status int, page string) {
		t.Helper()
		r := httptest.NewRequest("GET", "/v1/integrations/gmail/callback?state="+state+"&code=authcode", nil)
		w := httptest.NewRecorder()
		if err := s.callback(w, r); err != nil || w.Code != status || w.Body.String() != page || w.Header().Get("Content-Type") != "text/html; charset=utf-8" {
			t.Fatalf("callback: %d %q %v", w.Code, w.Body.String(), err)
		}
	}
	callback(state, 200, connectedPage)
	callback(state, 400, expiredPage)
	callback("unknown", 400, expiredPage)
	var count int
	var access, refresh []byte
	err = s.Events.DB().QueryRow(t.Context(), `SELECT access,refresh,(SELECT count(*) FROM events WHERE user_id=$1 AND kind='integration.connected') FROM email_connections WHERE address='connected@example.org' AND user_id=$1`, user).Scan(&access, &refresh, &count)
	if err != nil {
		t.Fatal(err)
	}
	for _, tok := range []struct {
		sealed []byte
		plain  string
	}{{access, "access"}, {refresh, "refresh"}} {
		got, err := s.Box.Open(tok.sealed)
		if err != nil || string(got) != tok.plain || string(tok.sealed) == tok.plain {
			t.Fatal("tokens not sealed correctly")
		}
	}
	if count != 1 {
		t.Fatalf("connected events: %d", count)
	}
}

func TestSyncClassifyRetry(t *testing.T) {
	s, user := testMailbox(t)
	ctx := t.Context()
	db := s.Events.DB()
	job, _, err := jobs.Upsert(ctx, db, user, jobs.Posting{Title: "Engineer", Company: "Fixture Co", Source: "demo"})
	if err != nil {
		t.Fatal(err)
	}
	app, err := jobs.OpenApplication(ctx, db, user, job)
	if err != nil {
		t.Fatal(err)
	}
	var conn string
	err = db.QueryRow(ctx, `INSERT INTO email_connections(user_id,address,access,refresh,expires_at) VALUES ($1,'box',$2,$3,now()) RETURNING id::text`, user, s.Box.Seal([]byte("old")), s.Box.Seal([]byte("first"))).Scan(&conn)
	if err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/token" {
			switch r.FormValue("refresh_token") {
			case "first":
				fmt.Fprint(w, `{"access_token":"updated","refresh_token":"rotated","expires_in":3600}`)
			case "rotated":
				w.WriteHeader(400)
				fmt.Fprint(w, `{"error":"invalid_grant","error_description":"PRIVATE"}`)
			default:
				t.Error("unexpected refresh token")
			}
			return
		}
		if r.Header.Get("Authorization") != "Bearer updated" {
			t.Error("wrong access bearer")
		}
		switch r.URL.Path {
		case "/messages":
			fmt.Fprint(w, `{"messages":[{"id":"1"},{"id":"2"}],"historyId":"cursor"}`)
		case "/messages/1":
			fmt.Fprint(w, `{"id":"1","payload":{"headers":[{"name":"Subject","value":"Interview"}]}}`)
		case "/messages/2":
			fmt.Fprint(w, `{"id":"2","payload":{"headers":[{"name":"Subject","value":"Coupons"}]}}`)
		default:
			http.NotFound(w, r)
		}
	}))
	defer srv.Close()
	s.Google.APIURL = srv.URL
	s.Google.TokenURL = srv.URL + "/token"
	sync := func() {
		t.Helper()
		if err := s.syncGmail(ctx, &work.Task{UserID: user, Kind: "sync_gmail"}); err != nil {
			t.Fatal(err)
		}
	}
	sync()
	sync()
	var access, refresh []byte
	var cursor string
	err = db.QueryRow(ctx, `SELECT access,refresh,history_id FROM email_connections WHERE id=$1`, conn).Scan(&access, &refresh, &cursor)
	if err != nil {
		t.Fatal(err)
	}
	openedAccess, errA := s.Box.Open(access)
	openedRefresh, errR := s.Box.Open(refresh)
	if errA != nil || errR != nil || string(openedAccess) != "updated" || string(openedRefresh) != "rotated" || bytes.Equal(access, openedAccess) || cursor != "cursor" {
		t.Fatal("rotated sealed tokens or cursor not persisted")
	}
	rows, err := db.Query(ctx, `SELECT kind FROM task_queue WHERE user_id=$1`, user)
	if err != nil {
		t.Fatal(err)
	}
	var kinds []string
	for rows.Next() {
		var k string
		if err := rows.Scan(&k); err != nil {
			t.Fatal(err)
		}
		kinds = append(kinds, k)
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		t.Fatal(err)
	}
	if len(kinds) != 2 {
		t.Fatalf("distinct classification tasks: %v", kinds)
	}
	for _, kind := range kinds {
		for range 2 {
			if err := s.classify(ctx, &work.Task{UserID: user, Kind: kind}); err != nil {
				t.Fatal(err)
			}
		}
	}
	var notices, interviews, changes, irrelevant int
	var stage string
	err = db.QueryRow(ctx, `SELECT (SELECT count(*) FROM notifications WHERE user_id=$1 AND kind='interview'),(SELECT count(*) FROM interviews WHERE user_id=$1),(SELECT count(*) FROM events WHERE user_id=$1 AND kind='application.updated'),(SELECT count(*) FROM emails WHERE connection_id=$2 AND kind='irrelevant' AND classified_at IS NOT NULL),(SELECT status FROM applications WHERE id=$3)`, user, conn, app).Scan(&notices, &interviews, &changes, &irrelevant, &stage)
	if err != nil {
		t.Fatal(err)
	}
	if notices != 1 || interviews != 1 || changes != 1 || irrelevant != 1 || stage != "interview" {
		t.Fatalf("notices=%d interviews=%d changes=%d irrelevant=%d status=%s", notices, interviews, changes, irrelevant, stage)
	}
	var outcomes int
	var detail string
	err = db.QueryRow(ctx, `SELECT count(*), COALESCE(max(detail::text),'') FROM feedback_signals WHERE user_id=$1 AND kind='email_outcome'`, user).Scan(&outcomes, &detail)
	if err != nil {
		t.Fatal(err)
	}
	if outcomes != 1 || !strings.Contains(detail, `"outcome": "interview"`) || strings.Contains(detail, "schedule") {
		t.Fatalf("interview reply must leave one outcome signal without the email's text: %d %s", outcomes, detail)
	}
	if _, err := db.Exec(ctx, `UPDATE email_connections SET expires_at=now() WHERE id=$1`, conn); err != nil {
		t.Fatal(err)
	}
	sync()
	sync()
	var status, lastError string
	var reconnects int
	err = db.QueryRow(ctx, `SELECT status,last_error,(SELECT count(*) FROM events WHERE kind='integration.reconnect_required' AND entity_id=$1::uuid::text) FROM email_connections WHERE id=$1`, conn).Scan(&status, &lastError, &reconnects)
	if err != nil {
		t.Fatal(err)
	}
	if status != "reconnect_required" || strings.Contains(lastError, "PRIVATE") || reconnects != 1 {
		t.Fatalf("revocation: %s event count %d", status, reconnects)
	}
}
