package ai

import (
	"context"
	"net"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

func TestInternalAddressesAreBlocked(t *testing.T) {
	for _, s := range []string{"127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254",
		"100.64.0.1", "0.0.0.0", "255.255.255.255", "::1", "fd00::1", "fe80::1", "::ffff:127.0.0.1"} {
		if !IsInternal(net.ParseIP(s)) {
			t.Errorf("%s must be internal", s)
		}
	}
	for _, s := range []string{"8.8.8.8", "1.1.1.1", "100.128.0.1", "2606:4700:4700::1111"} {
		if IsInternal(net.ParseIP(s)) {
			t.Errorf("%s is public", s)
		}
	}
}

func TestBaseURLsMustBePublicHTTPS(t *testing.T) {
	ctx := context.Background()
	for _, raw := range []string{"http://example.com/v1", "https://127.0.0.1/v1", "https://user:pw@example.com/v1", "not a url"} {
		if _, err := CheckBaseURL(ctx, raw, false); err == nil {
			t.Errorf("%q accepted", raw)
		}
	}
	got, err := CheckBaseURL(ctx, "http://127.0.0.1:11434/v1/", true)
	if err != nil || got != "http://127.0.0.1:11434/v1" {
		t.Fatalf("local URL with allowLocal: %q %v", got, err)
	}
}

// The guard runs at connect time, so a host that resolves inward later is still refused.
func TestClientRefusesInternalAddressesAtDialTime(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	defer srv.Close()
	if _, err := Client(false, 2*time.Second).Get(srv.URL); err == nil {
		t.Fatal("connected to loopback without allowLocal")
	}
	if resp, err := Client(true, 2*time.Second).Get(srv.URL); err != nil {
		t.Fatalf("allowLocal client: %v", err)
	} else {
		resp.Body.Close()
	}
}

func TestOpenAICompletionAndRedirectRefusal(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/redirect/chat/completions" {
			http.Redirect(w, r, "http://169.254.169.254/latest", http.StatusFound)
			return
		}
		if r.Header.Get("Authorization") != "Bearer k" {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		w.Write([]byte(`{"choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":3,"completion_tokens":1}}`))
	}))
	defer srv.Close()
	c, err := NewOpenAI(srv.URL, "k", "m", true).Complete(context.Background(), "s", "u")
	if err != nil || c.Text != "hi" || c.Usage.InputTokens != 3 || c.Model != "m" {
		t.Fatalf("completion: %+v %v", c, err)
	}
	if _, err := NewOpenAI(srv.URL+"/redirect", "k", "m", true).Complete(context.Background(), "s", "u"); err == nil {
		t.Fatal("followed a redirect")
	}
}
