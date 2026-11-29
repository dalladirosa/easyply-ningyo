// Package secret seals data at rest and makes API tokens. The sealed format matches the
// Rust server byte for byte: a 12-byte random nonce followed by the AES-256-GCM ciphertext
// and tag, no associated data.
package secret

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
)

const nonceSize = 12

// Box seals and opens blobs with one key.
type Box struct {
	aead cipher.AEAD
}

// NewBox takes the base64 (standard alphabet) encoding of a 32-byte key.
func NewBox(b64 string) (*Box, error) {
	if b64 == "" {
		return nil, errors.New("ENCRYPTION_KEY unset")
	}
	key, err := base64.StdEncoding.DecodeString(b64)
	if err != nil {
		return nil, fmt.Errorf("ENCRYPTION_KEY is not base64: %w", err)
	}
	if len(key) != 32 {
		return nil, errors.New("ENCRYPTION_KEY must decode to 32 bytes")
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	aead, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	return &Box{aead: aead}, nil
}

// Seal returns nonce || ciphertext.
func (b *Box) Seal(plaintext []byte) []byte {
	out := make([]byte, nonceSize, nonceSize+len(plaintext)+b.aead.Overhead())
	if _, err := rand.Read(out); err != nil {
		panic("secret: system randomness unavailable: " + err.Error())
	}
	return b.aead.Seal(out, out[:nonceSize], plaintext, nil)
}

// Open reverses Seal.
func (b *Box) Open(blob []byte) ([]byte, error) {
	if len(blob) <= nonceSize {
		return nil, errors.New("ciphertext too short")
	}
	plain, err := b.aead.Open(nil, blob[:nonceSize], blob[nonceSize:], nil)
	if err != nil {
		return nil, errors.New("decryption failed")
	}
	return plain, nil
}

// TokenHash is how tokens are stored: lowercase hex SHA-256, never the token itself.
func TokenHash(token string) string {
	sum := sha256.Sum256([]byte(token))
	return hex.EncodeToString(sum[:])
}

// NewToken returns a fresh API token: "ci_" + 32 random bytes, base64url without padding.
func NewToken() string {
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		panic("secret: system randomness unavailable: " + err.Error())
	}
	return "ci_" + base64.RawURLEncoding.EncodeToString(raw)
}
