package main

import (
	"bytes"
	"context"
	"strings"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/bootstrap"
	"github.com/dalladirosa/easyply-ningyo/server/internal/keychain"
)

type memKeychain map[string]string

func (m memKeychain) Get(_ context.Context, s, a string) (string, error) {
	if v, ok := m[s+"/"+a]; ok {
		return v, nil
	}
	return "", keychain.ErrNotFound
}

func (m memKeychain) Set(_ context.Context, s, a, v string) error {
	m[s+"/"+a] = v
	return nil
}

func set(t *testing.T, kc memKeychain, input string) (string, error) {
	t.Helper()
	var out bytes.Buffer
	hidden := []bool{}
	err := googleClientSet(context.Background(), kc, strings.NewReader(input), &out, false,
		func(h bool) { hidden = append(hidden, h) })
	if len(hidden) != 0 && (len(hidden) != 2 || !hidden[0] || hidden[1]) {
		t.Fatalf("echo not restored: %v", hidden)
	}
	return out.String(), err
}

func TestSetStoresIDAndSecretWithoutPrintingThem(t *testing.T) {
	kc := memKeychain{}
	out, err := set(t, kc, "42-abc.apps.googleusercontent.com\nGOCSPX-secret\n")
	if err != nil {
		t.Fatal(err)
	}
	if kc["career-island/google-client-id"] != "42-abc.apps.googleusercontent.com" ||
		kc["career-island/google-client-secret"] != "GOCSPX-secret" {
		t.Fatalf("stored %v", kc)
	}
	if strings.Contains(out, "GOCSPX-secret") {
		t.Fatalf("secret echoed: %q", out)
	}
}

func TestSetAcceptsASecretWithoutTrailingNewline(t *testing.T) {
	kc := memKeychain{}
	if _, err := set(t, kc, "42-abc.apps.googleusercontent.com\nGOCSPX-secret"); err != nil {
		t.Fatal(err)
	}
	if kc["career-island/google-client-secret"] != "GOCSPX-secret" {
		t.Fatalf("stored %v", kc)
	}
}

func TestSetRejectsBadInputAndStoresNothing(t *testing.T) {
	for name, input := range map[string]string{
		"empty":           "",
		"id only":         "42-abc.apps.googleusercontent.com\n",
		"not a client id": "hello\nGOCSPX-secret\n",
		"empty secret":    "42-abc.apps.googleusercontent.com\n\n",
		"quoted secret":   "42-abc.apps.googleusercontent.com\nab\"cd\n",
	} {
		kc := memKeychain{}
		if _, err := set(t, kc, input); err == nil {
			t.Errorf("%s: accepted", name)
		}
		if len(kc) != 0 {
			t.Errorf("%s: wrote %v", name, kc)
		}
	}
}

func TestStatusNeverShowsTheSecret(t *testing.T) {
	var out bytes.Buffer
	if err := googleClientStatus(context.Background(), memKeychain{}, &out); err != nil || !strings.Contains(out.String(), "no Google OAuth client") {
		t.Fatalf("empty: %q %v", out.String(), err)
	}
	kc := memKeychain{"career-island/" + bootstrap.GoogleIDAccount: "42-abc.apps.googleusercontent.com"}
	out.Reset()
	if err := googleClientStatus(context.Background(), kc, &out); err != nil || !strings.Contains(out.String(), "secret is missing") {
		t.Fatalf("half: %q %v", out.String(), err)
	}
	kc["career-island/"+bootstrap.GoogleSecretAccount] = "GOCSPX-secret"
	out.Reset()
	if err := googleClientStatus(context.Background(), kc, &out); err != nil || strings.Contains(out.String(), "GOCSPX") || !strings.Contains(out.String(), "42-abc") {
		t.Fatalf("full: %q %v", out.String(), err)
	}
}
