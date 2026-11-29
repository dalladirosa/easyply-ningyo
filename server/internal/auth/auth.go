// Package auth stores accounts and API tokens. Tokens are kept only as their SHA-256 hex
// digest; the token itself is returned once, when it is made.
package auth

import (
	"context"
	"errors"
	"net/http"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
)

type Service struct {
	db  *pgxpool.Pool
	ttl time.Duration
}

func New(db *pgxpool.Pool, ttl time.Duration) *Service {
	return &Service{db: db, ttl: ttl}
}

// Authenticate implements httpx.Authenticator.
func (s *Service) Authenticate(ctx context.Context, token string) (httpx.User, error) {
	var u httpx.User
	err := s.db.QueryRow(ctx,
		`SELECT u.id::text, u.email FROM api_tokens t JOIN users u ON u.id = t.user_id
		 WHERE t.token_hash = $1 AND (t.expires_at IS NULL OR t.expires_at > now())`,
		secret.TokenHash(token)).Scan(&u.ID, &u.Email)
	if errors.Is(err, pgx.ErrNoRows) {
		return httpx.User{}, apperr.ErrUnauthorized
	}
	return u, err
}

// CreateUser makes (or reuses) the account for email and returns a new token for it.
func (s *Service) CreateUser(ctx context.Context, email string) (string, error) {
	var id string
	err := s.db.QueryRow(ctx,
		`INSERT INTO users (email) VALUES ($1)
		 ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email RETURNING id::text`, email).Scan(&id)
	if err != nil {
		return "", err
	}
	return s.IssueToken(ctx, id, "")
}

// IssueToken adds a token for an existing user; name is optional.
func (s *Service) IssueToken(ctx context.Context, userID, name string) (string, error) {
	token := secret.NewToken()
	_, err := s.db.Exec(ctx,
		`INSERT INTO api_tokens (user_id, token_hash, name, expires_at)
		 VALUES ($1, $2, NULLIF($3, ''), now() + make_interval(secs => $4))`,
		userID, secret.TokenHash(token), name, s.ttl.Seconds())
	return token, err
}

// Register mounts POST /v1/tokens.
func (s *Service) Register(rt *httpx.Router) {
	rt.Authed("POST /v1/tokens", s.issue)
}

// POST /v1/tokens {name?} -> {token}, shown once.
func (s *Service) issue(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body struct {
		Name string `json:"name"`
	}
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	token, err := s.IssueToken(r.Context(), u.ID, body.Name)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, http.StatusOK, map[string]string{"token": token})
	return nil
}
