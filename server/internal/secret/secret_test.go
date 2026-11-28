package secret

import (
	"bytes"
	"encoding/base64"
	"strings"
	"testing"
)

// Fixed key and a blob sealed by the Rust server's Crypto::seal (generated once from
// crates/server), so documents and OAuth tokens stored by either server open in the other.
const (
	rustKey  = "jz/QuGgKWReS2Xe9BinM8nfeKEjHppPKRx7gi/TLPYA="
	rustBlob = "MfZF1U/MGzXk+eFxtOttNkS7moEcGXoBruu142iv5OIsKRamspSDtDmB"
)

func TestOpensRustSealedBlob(t *testing.T) {
	box, err := NewBox(rustKey)
	if err != nil {
		t.Fatal(err)
	}
	blob, _ := base64.StdEncoding.DecodeString(rustBlob)
	plain, err := box.Open(blob)
	if err != nil {
		t.Fatalf("open Rust blob: %v", err)
	}
	if string(plain) != "sealed by rust" {
		t.Fatalf("plaintext %q", plain)
	}
}

func TestSealOpenRoundTripAndTamper(t *testing.T) {
	box, _ := NewBox(rustKey)
	a, b := box.Seal([]byte("cv bytes")), box.Seal([]byte("cv bytes"))
	if bytes.Equal(a[:nonceSize], b[:nonceSize]) {
		t.Fatal("nonce reused")
	}
	if plain, err := box.Open(a); err != nil || string(plain) != "cv bytes" {
		t.Fatalf("round trip: %q %v", plain, err)
	}
	a[len(a)-1] ^= 1
	if _, err := box.Open(a); err == nil {
		t.Fatal("tampered blob opened")
	}
}

func TestKeyValidation(t *testing.T) {
	for _, k := range []string{"", "not base64!", base64.StdEncoding.EncodeToString(make([]byte, 16))} {
		if _, err := NewBox(k); err == nil {
			t.Fatalf("key %q accepted", k)
		}
	}
}

func TestTokens(t *testing.T) {
	tok := NewToken()
	if !strings.HasPrefix(tok, "ci_") || len(tok) != 3+43 {
		t.Fatalf("token shape %q", tok)
	}
	// Same digest the Rust server stores: sha256("abc").
	if TokenHash("abc") != "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" {
		t.Fatal("token hash differs from sha256 hex")
	}
}
