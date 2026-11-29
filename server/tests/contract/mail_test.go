package contract

import (
	"net/http"
	"net/url"
	"strings"
	"testing"
)

func TestMailIntegrations(t *testing.T) {
	u := newUser(t, "mail")
	path := "/v1/integrations"
	items := func() []any {
		return list(call(t, u, "GET", path, nil).expect(t, 200, "integrations").body, "integrations")
	}
	if got := items(); len(got) != 0 {
		t.Fatalf("new account integrations: %v", got)
	}
	conn := seedMailbox(t, u)
	other := newUser(t, "mail-other")
	call(t, other, "PATCH", path+"/"+conn, map[string]bool{"enabled": false}).expect(t, 404, "foreign mailbox")
	call(t, u, "PATCH", path+"/"+conn, map[string]bool{"enabled": true}).expect(t, 204, "enable")
	row := find(items(), "id", conn)
	if get(row, "enabled") != true || str(row, "address") != "reader@example.test" || str(row, "provider") != "gmail" {
		t.Fatalf("enabled integration: %v", row)
	}
	call(t, u, "PATCH", path+"/"+conn, map[string]bool{"enabled": false}).expect(t, 204, "disable")
	call(t, u, "POST", path+"/"+conn+"/sync", nil).expect(t, 202, "request sync")
	call(t, other, "DELETE", path+"/"+conn, nil).expect(t, 404, "foreign deletion")
	call(t, u, "DELETE", path+"/"+conn, nil).expect(t, 204, "delete")
	if got := items(); len(got) != 0 {
		t.Fatalf("after delete: %v", got)
	}
}

func seedMailbox(t *testing.T, u user) string {
	t.Helper()
	return scalar[string](t, `INSERT INTO email_connections(user_id,address,access,refresh,expires_at,enabled) VALUES ($1,'reader@example.test','x','x',now(),false) RETURNING id::text`, u.id)
}

func TestMailGmailTicket(t *testing.T) {
	u := newUser(t, "gmail-ticket")
	r := call(t, u, "POST", "/v1/integrations/gmail/ticket", nil)
	if r.status == 422 {
		msg := str(r.body, "error", "message")
		if !strings.Contains(msg, "career-server google-client set") || !strings.Contains(msg, "GOOGLE_CLIENT_ID") {
			t.Fatalf("not-configured message is not actionable: %s", r.raw)
		}
		start := call(t, user{}, "GET", "/v1/integrations/gmail/start?t=unconfigured", nil).expect(t, 422, "start without credentials")
		if str(start.body, "error", "message") != msg {
			t.Fatalf("start: %s", start.raw)
		}
		return
	}
	r.expect(t, 200, "issue ticket")
	link, err := url.Parse(str(r.body, "url"))
	if err != nil {
		t.Fatal(err)
	}
	if link.Path != "/v1/integrations/gmail/start" || link.Query().Get("t") == "" {
		t.Fatalf("invalid start link: %q", link.Path)
	}
	browser := &http.Client{Transport: client.Transport, Timeout: client.Timeout, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	resp, err := browser.Get(baseURL + link.RequestURI())
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusSeeOther {
		t.Fatalf("start returned %s", resp.Status)
	}
	google, err := resp.Location()
	if err != nil {
		t.Fatal(err)
	}
	q := google.Query()
	if google.Host != "accounts.google.com" || q.Get("state") == "" || q.Get("code_challenge") == "" || q.Get("code_challenge_method") != "S256" {
		t.Fatal("invalid Google OAuth redirect")
	}
	call(t, user{}, "GET", link.RequestURI(), nil).expect(t, 422, "spent ticket")
}

func TestMailExpiredCallback(t *testing.T) {
	r := call(t, user{}, "GET", "/v1/integrations/gmail/callback?state=unknown&code=unused", nil)
	if r.status != 400 || !strings.Contains(string(r.raw), "<h1>This link expired.</h1>") {
		t.Fatalf("expired link: %d %s", r.status, r.raw)
	}
}

func TestMailInbox(t *testing.T) {
	u := newUser(t, "inbox")
	conn := seedMailbox(t, u)
	email := scalar[string](t, `INSERT INTO emails(connection_id,external_id,sender,subject,snippet,kind,match_score,received_at)
		VALUES ($1,'m1','Careers','Job interview','Hello','interview',90,'2021-11-07T01:15:02-08:00') RETURNING id::text`, conn)
	interview := scalar[string](t, `INSERT INTO interviews(user_id,email_id,company,role,location) VALUES ($1,$2,'Example','Engineer','Remote') RETURNING id::text`, u.id, email)
	notice := scalar[string](t, `INSERT INTO notifications(user_id,kind,title,body,entity_id,entity_kind) VALUES ($1,'interview','Interview invitation','Hello',$2,'email') RETURNING id::text`, u.id, email)
	inbox := call(t, u, "GET", "/v1/emails?kind=interview", nil).expect(t, 200, "interview mail")
	row := find(list(inbox.body, "emails"), "id", email)
	if str(row, "sender") != "Careers" || str(row, "subject") != "Job interview" || get(row, "match_score") != float64(90) || str(row, "received_at") != "2021-11-07T09:15:02Z" {
		t.Fatalf("mail: %v", row)
	}
	if got := list(call(t, u, "GET", "/v1/emails?kind=rejection", nil).expect(t, 200, "no rejection").body, "emails"); len(got) != 0 {
		t.Fatalf("filter: %v", got)
	}
	row = find(list(call(t, u, "GET", "/v1/interviews", nil).expect(t, 200, "interviews").body, "interviews"), "id", interview)
	if str(row, "location") != "Remote" || str(row, "role") != "Engineer" || get(row, "scheduled_at") != nil {
		t.Fatalf("interview: %v", row)
	}
	getNotice := func() any {
		return find(list(call(t, u, "GET", "/v1/notifications", nil).expect(t, 200, "notifications").body, "notifications"), "id", notice)
	}
	if row := getNotice(); get(row, "unread") != true || str(row, "entity_id") != email {
		t.Fatalf("new notification: %v", row)
	}
	other := newUser(t, "inbox-other")
	call(t, other, "POST", "/v1/notifications/"+notice+"/read", nil).expect(t, 204, "foreign mark read")
	if get(getNotice(), "unread") != true {
		t.Fatal("another user marked notification read")
	}
	call(t, u, "POST", "/v1/notifications/"+notice+"/read", nil).expect(t, 204, "mark read")
	if get(getNotice(), "unread") != false {
		t.Fatal("still unread")
	}
}
