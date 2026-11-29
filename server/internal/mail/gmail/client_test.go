package gmail

import (
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"reflect"
	"testing"
	"time"
)

func TestRefresh(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != "POST" || r.FormValue("client_id") != "cid" || r.FormValue("client_secret") != "secret" || r.FormValue("grant_type") != "refresh_token" {
			t.Error("wrong token request")
		}
		if r.FormValue("refresh_token") == "revoked" {
			w.WriteHeader(400)
			fmt.Fprint(w, `{"error":"invalid_grant","error_description":"sensitive detail"}`)
			return
		}
		fmt.Fprint(w, `{"access_token":"fresh","refresh_token":"rotated","expires_in":3600}`)
	}))
	defer srv.Close()
	c := New("cid", "secret", "https://app")
	c.TokenURL = srv.URL
	got, err := c.Refresh(t.Context(), "good")
	if err != nil || got != (Tokens{"fresh", "rotated", 3600}) {
		t.Fatalf("refresh: %#v %v", got, err)
	}
	_, err = c.Refresh(t.Context(), "revoked")
	if !errors.Is(err, ErrInvalidGrant) || err.Error() != "google token: invalid_grant" {
		t.Fatalf("revoked: %v", err)
	}
}

func TestInboxMessages(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer access" {
			t.Error("missing access token")
		}
		switch r.URL.Path {
		case "/messages":
			if r.URL.Query().Get("labelIds") != "INBOX" || r.URL.Query().Get("maxResults") != "50" {
				t.Error("wrong inbox filter")
			}
			fmt.Fprint(w, `{"messages":[{"id":"one"},{"id":"two"}],"historyId":"890"}`)
		case "/messages/one":
			if r.URL.Query().Get("format") != "full" {
				t.Error("missing full format")
			}
			fmt.Fprint(w, `{"id":"one","threadId":"thread","snippet":"snip","internalDate":"1690000000123","payload":{"headers":[{"name":"FROM","value":"recruiter"},{"name":"subject","value":"Invitation"}],"parts":[{"mimeType":"multipart/alternative","parts":[{"mimeType":"text/plain","body":{"data":"cGxhaW4gYm9keQ"}},{"mimeType":"text/html","body":{"data":"PGI-aHRtbDwvYj4"}}]}]}}`)
		case "/messages/two":
			fmt.Fprint(w, `{"id":"two","internalDate":"n/a","payload":{"body":{"data":"aGVsbG8"}}}`)
		default:
			http.NotFound(w, r)
		}
	}))
	defer srv.Close()
	c := New("cid", "secret", "https://app")
	c.APIURL = srv.URL
	ctx := t.Context()
	ids, h, err := c.List(ctx, "access")
	if err != nil || !reflect.DeepEqual(ids, []string{"one", "two"}) || h == nil || *h != "890" {
		t.Fatalf("page: %v %v %v", ids, h, err)
	}
	m, err := c.Fetch(ctx, "access", ids[0])
	if err != nil || m.Body != "plain body" || m.ThreadID != "thread" || m.Subject != "Invitation" || m.Sender != "recruiter" || m.Snippet != "snip" || m.ReceivedAt == nil || !m.ReceivedAt.Equal(time.UnixMilli(1690000000123)) {
		t.Fatalf("message: %#v %v", m, err)
	}
	m, err = c.Fetch(ctx, "access", ids[1])
	if err != nil || m.Body != "hello" || m.ReceivedAt != nil {
		t.Fatalf("single part: %#v %v", m, err)
	}
}

func TestAuthorizeURL(t *testing.T) {
	c := New("cid", "secret", "https://app")
	link, err := url.Parse(c.AuthorizeURL("state", "challenge"))
	if err != nil {
		t.Fatal(err)
	}
	q := link.Query()
	for k, v := range map[string]string{"state": "state", "code_challenge": "challenge", "code_challenge_method": "S256", "client_id": "cid", "prompt": "consent", "access_type": "offline", "response_type": "code", "redirect_uri": "https://app/v1/integrations/gmail/callback", "scope": "openid email https://www.googleapis.com/auth/gmail.readonly"} {
		if q.Get(k) != v {
			t.Errorf("%s = %q", k, q.Get(k))
		}
	}
}
