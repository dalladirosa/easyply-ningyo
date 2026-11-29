package bootstrap

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/keychain"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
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

func TestKeyIsCreatedOnceForAnEmptyDatabase(t *testing.T) {
	db, kc, ctx := storetest.New(t), memKeychain{}, context.Background()
	first, err := EncryptionKey(ctx, db, kc)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := secret.NewBox(first); err != nil {
		t.Fatalf("generated key unusable: %v", err)
	}
	again, _ := EncryptionKey(ctx, db, kc)
	if again != first {
		t.Fatal("a stored key was replaced")
	}
}

// Losing the key while sealed data exists must stop start-up, not mint a key that can't
// open that data.
func TestMissingKeyWithSealedDataRefusesToStart(t *testing.T) {
	db, ctx := storetest.New(t), context.Background()
	user := storetest.User(t, db)
	db.Exec(ctx, `INSERT INTO source_documents (user_id, filename, content_type, blob, byte_len, sha256)
	              VALUES ($1, 'cv.pdf', 'application/pdf', '\x00', 1, 'x')`, user)
	kc := memKeychain{}
	if _, err := EncryptionKey(ctx, db, kc); err == nil {
		t.Fatal("generated a key over existing sealed data")
	}
	if len(kc) != 0 {
		t.Fatal("wrote a key anyway")
	}
}

func TestTokenIsIssuedOnceAndReplacedWhenRevoked(t *testing.T) {
	db, ctx := storetest.New(t), context.Background()
	path := filepath.Join(t.TempDir(), "island", "token")
	read := func() string {
		b, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		return strings.TrimSpace(string(b))
	}
	if err := EnsureToken(ctx, db, path); err != nil {
		t.Fatal(err)
	}
	first := read()
	if fi, _ := os.Stat(path); fi.Mode().Perm() != 0o600 {
		t.Fatalf("token file mode %v, want 0600", fi.Mode().Perm())
	}
	if di, _ := os.Stat(filepath.Dir(path)); di.Mode().Perm() != 0o700 {
		t.Fatalf("token dir mode %v, want 0700", di.Mode().Perm())
	}
	if err := EnsureToken(ctx, db, path); err != nil || read() != first {
		t.Fatalf("a valid token was replaced (%v)", err)
	}
	db.Exec(ctx, `DELETE FROM api_tokens`)
	if err := EnsureToken(ctx, db, path); err != nil {
		t.Fatal(err)
	}
	second := read()
	var ok bool
	db.QueryRow(ctx, `SELECT EXISTS (SELECT 1 FROM api_tokens WHERE token_hash = $1 AND expires_at IS NULL)`,
		secret.TokenHash(second)).Scan(&ok)
	if second == first || !ok {
		t.Fatal("revoked token not replaced by a stored, non-expiring one")
	}
}

func TestGoogleClientFromKeychainWhenEnvIsAbsent(t *testing.T) {
	kc := memKeychain{
		Service + "/" + GoogleIDAccount:     "123.apps.googleusercontent.com",
		Service + "/" + GoogleSecretAccount: "s3cret\n",
	}
	id, secret, err := GoogleClient(context.Background(), kc, "", "")
	if err != nil || id != "123.apps.googleusercontent.com" || secret != "s3cret" {
		t.Fatalf("got %q %q %v", id, secret, err)
	}
}

func TestGoogleClientEnvWinsAsAPair(t *testing.T) {
	kc := memKeychain{
		Service + "/" + GoogleIDAccount:     "keychain-id",
		Service + "/" + GoogleSecretAccount: "keychain-secret",
	}
	for _, c := range [][2]string{{"env-id", "env-secret"}, {"env-id", ""}, {"", "env-secret"}} {
		id, secret, err := GoogleClient(context.Background(), kc, c[0], c[1])
		if err != nil || id != c[0] || secret != c[1] {
			t.Fatalf("env %v: got %q %q %v", c, id, secret, err)
		}
	}
}

func TestGoogleClientNeedsBothKeychainItems(t *testing.T) {
	kc := memKeychain{Service + "/" + GoogleIDAccount: "123.apps.googleusercontent.com"}
	id, secret, err := GoogleClient(context.Background(), kc, "", "")
	if err != nil || id != "" || secret != "" {
		t.Fatalf("half a client was used: %q %q %v", id, secret, err)
	}
	id, secret, err = GoogleClient(context.Background(), memKeychain{}, "", "")
	if err != nil || id != "" || secret != "" {
		t.Fatalf("empty keychain: %q %q %v", id, secret, err)
	}
}

type failingKeychain struct{ memKeychain }

func (failingKeychain) Get(context.Context, string, string) (string, error) {
	return "", context.DeadlineExceeded
}

func TestGoogleClientReportsAnUnreadableKeychain(t *testing.T) {
	id, secret, err := GoogleClient(context.Background(), failingKeychain{}, "", "")
	if err == nil || id != "" || secret != "" {
		t.Fatalf("got %q %q %v", id, secret, err)
	}
}
