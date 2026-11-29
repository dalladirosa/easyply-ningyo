// Package bootstrap makes the local server usable without any manual setup. Enabled by
// LOCAL_BOOTSTRAP=1 (the launch agent sets it); tests and development runs leave it off so
// they never touch the real Keychain or token file.
//
//   - Encryption key: ENCRYPTION_KEY if set, else the Keychain item career-island /
//     encryption-key, which only the server reads (through /usr/bin/security, so no
//     prompt). A missing key is generated only while nothing sealed exists yet; otherwise
//     start-up fails, because a new key could not open the old data.
//   - Google OAuth client (Gmail): GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET if set, else the
//     Keychain items career-island / google-client-id and google-client-secret (both needed),
//     stored by
//     `career-server google-client set`. Missing items leave Gmail off.
//   - API token: one local account, and a valid non-expiring token in
//     ~/.career-island/token (0600 in a 0700 directory), which the island app reads. Not the
//     Keychain: an item written by /usr/bin/security makes macOS ask for the login password
//     when the unsigned app reads it. A missing or revoked token is replaced; a valid one is
//     left alone.
package bootstrap

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/keychain"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
)

const (
	Service    = "career-island"
	KeyAccount = "encryption-key"
	// GoogleIDAccount and GoogleSecretAccount hold the Gmail OAuth client.
	GoogleIDAccount     = "google-client-id"
	GoogleSecretAccount = "google-client-secret"
	// LocalEmail is the single account a local install uses.
	LocalEmail = "me@localhost"
)

// Store is the Keychain, as an interface so tests use a map.
type Store interface {
	Get(ctx context.Context, service, account string) (string, error)
	Set(ctx context.Context, service, account, value string) error
}

// Keychain is the real login Keychain.
type Keychain struct{}

func (Keychain) Get(ctx context.Context, s, a string) (string, error) { return keychain.Get(ctx, s, a) }
func (Keychain) Set(ctx context.Context, s, a, v string) error        { return keychain.Set(ctx, s, a, v) }

// EncryptionKey returns the key to use, creating and storing one only for a database that
// holds no sealed data yet.
func EncryptionKey(ctx context.Context, db *pgxpool.Pool, kc Store) (string, error) {
	key, err := kc.Get(ctx, Service, KeyAccount)
	if err == nil {
		return key, nil
	}
	if !errors.Is(err, keychain.ErrNotFound) {
		return "", err
	}
	var sealed bool
	if err := db.QueryRow(ctx, `SELECT
		  EXISTS (SELECT 1 FROM source_documents)
		  OR EXISTS (SELECT 1 FROM email_connections)
		  OR EXISTS (SELECT 1 FROM agent_providers)`).Scan(&sealed); err != nil {
		return "", err
	}
	if sealed {
		return "", errors.New("the database holds encrypted data but the Keychain has no encryption key; " +
			"restore the career-island/encryption-key item or set ENCRYPTION_KEY")
	}
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		return "", err
	}
	key = base64.StdEncoding.EncodeToString(raw)
	if err := kc.Set(ctx, Service, KeyAccount, key); err != nil {
		return "", err
	}
	return key, nil
}

// GoogleClient returns the Gmail OAuth client. Values from the environment win as a pair
// (an ID from one place and a secret from another would never match); only when both are
// empty is the Keychain read. A missing item is not an error (Gmail stays off); an
// unreadable Keychain is.
func GoogleClient(ctx context.Context, kc Store, id, secret string) (string, string, error) {
	if id != "" || secret != "" {
		return id, secret, nil
	}
	read := func(account string) (string, error) {
		v, err := kc.Get(ctx, Service, account)
		if errors.Is(err, keychain.ErrNotFound) {
			return "", nil
		}
		return strings.TrimSpace(v), err
	}
	id, err := read(GoogleIDAccount)
	if err != nil {
		return "", "", err
	}
	secret, err = read(GoogleSecretAccount)
	if err != nil {
		return "", "", err
	}
	if id == "" || secret == "" {
		return "", "", nil
	}
	return id, secret, nil
}

// TokenFile is where the island app looks for its token: ~/.career-island/token.
func TokenFile() (string, error) {
	home, err := os.UserHomeDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(home, ".career-island", "token"), nil
}

// EnsureToken makes sure the file at path holds a working token for the local account.
func EnsureToken(ctx context.Context, db *pgxpool.Pool, path string) error {
	var user string
	err := db.QueryRow(ctx,
		`INSERT INTO users (email) VALUES ($1)
		 ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email RETURNING id::text`, LocalEmail).Scan(&user)
	if err != nil {
		return err
	}
	raw, err := os.ReadFile(path)
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	if current := strings.TrimSpace(string(raw)); current != "" {
		var valid bool
		if err := db.QueryRow(ctx, `SELECT EXISTS (
			  SELECT 1 FROM api_tokens WHERE user_id = $1 AND token_hash = $2
			    AND (expires_at IS NULL OR expires_at > now()))`, user, secret.TokenHash(current)).Scan(&valid); err != nil {
			return err
		}
		if valid {
			return nil
		}
	}
	token := secret.NewToken()
	if _, err := db.Exec(ctx,
		`INSERT INTO api_tokens (user_id, token_hash, name) VALUES ($1, $2, 'island (local bootstrap)')`,
		user, secret.TokenHash(token)); err != nil {
		return err
	}
	if err := writePrivate(path, token+"\n"); err != nil {
		return fmt.Errorf("store the island token: %w", err)
	}
	return nil
}

// writePrivate replaces path atomically with an owner-only file in an owner-only directory.
func writePrivate(path, content string) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	if err := os.Chmod(dir, 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".token-*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	if err := tmp.Chmod(0o600); err != nil {
		tmp.Close()
		return err
	}
	if _, err := tmp.WriteString(content); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), path)
}
