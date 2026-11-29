package mail

import (
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"io"
	"net/http"
	"unicode/utf8"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/jackc/pgx/v5"
)

// gmailNotConfigured is what clients see when no Google OAuth client is set.
const gmailNotConfigured = "Gmail is not set up: store a Google OAuth client with " +
	"`career-server google-client set` (or set GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET) " +
	"and restart the server; the README explains how to create the client"

func (s *Service) oauthConfigured() error {
	if s.Config.GoogleClientID == "" || s.Config.GoogleClientSecret == "" {
		return apperr.Invalid(gmailNotConfigured)
	}
	return nil
}

// ticket issues a one-use bearer-less start link. Only the separate, sealed-verifier state is eligible for token exchange.
func (s *Service) ticket(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	if err := s.oauthConfigured(); err != nil {
		return err
	}
	ticket := secret.NewToken() + secret.NewToken()
	_, err := s.Events.DB().Exec(r.Context(), `
		INSERT INTO oauth_states (state, user_id, verifier, expires_at)
		VALUES ($1, $2, '\x', now() + interval '60 seconds')`, "t_"+ticket, u.ID)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.GmailTicket{URL: s.Config.PublicURL + "/v1/integrations/gmail/start?t=" + ticket})
	return nil
}

func (s *Service) start(w http.ResponseWriter, r *http.Request) error {
	if err := s.oauthConfigured(); err != nil {
		return err
	}
	var entropy [32]byte
	_, _ = rand.Read(entropy[:])
	verifier := base64.RawURLEncoding.EncodeToString(entropy[:])
	sum := sha256.Sum256([]byte(verifier))
	challenge := base64.RawURLEncoding.EncodeToString(sum[:])
	state := secret.NewToken()
	tag, err := s.Events.DB().Exec(r.Context(), `
		WITH ticket AS (
			DELETE FROM oauth_states WHERE state=$1 AND used_at IS NULL AND expires_at>now()
			RETURNING user_id
		)
		INSERT INTO oauth_states (state, user_id, verifier, expires_at)
		SELECT $2, user_id, $3, now() + interval '10 minutes' FROM ticket`,
		"t_"+r.URL.Query().Get("t"), state, s.Box.Seal([]byte(verifier)))
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return apperr.Invalid("link expired or invalid")
	}
	w.Header().Set("Location", s.Google.AuthorizeURL(state, challenge))
	w.WriteHeader(http.StatusSeeOther)
	return nil
}

const pagePrefix = "<!doctype html><title>Career Island</title><body style='font-family:sans-serif;background:#0B0B0F;color:#F4F4F6;display:grid;place-items:center;height:100vh;margin:0'><div>"
const connectedPage = pagePrefix + "<h1>Gmail connected.</h1><p>You can close this tab and return to Career Island.</p></div>"
const expiredPage = pagePrefix + "<h1>This link expired.</h1><p>Start again from Career Island settings.</p></div>"

func html(w http.ResponseWriter, status int, page string) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.WriteHeader(status)
	_, _ = io.WriteString(w, page)
}

func (s *Service) callback(w http.ResponseWriter, r *http.Request) error {
	ctx := r.Context()
	q := r.URL.Query()
	var user string
	var sealed []byte
	err := s.Events.DB().QueryRow(ctx, `
		UPDATE oauth_states SET used_at=now()
		WHERE state=$1 AND octet_length(verifier)>0 AND used_at IS NULL AND expires_at>now()
		RETURNING user_id::text, verifier`, q.Get("state")).Scan(&user, &sealed)
	if errors.Is(err, pgx.ErrNoRows) {
		html(w, 400, expiredPage)
		return nil
	}
	if err != nil {
		return err
	}
	if q.Has("error") {
		html(w, 200, expiredPage)
		return nil
	}
	if err = s.oauthConfigured(); err != nil {
		return err
	}
	verifier, err := s.Box.Open(sealed)
	if err != nil || !utf8.Valid(verifier) {
		return apperr.Invalid("bad oauth verifier")
	}
	tokens, err := s.Google.Exchange(ctx, q.Get("code"), string(verifier))
	if err != nil {
		return apperr.UpstreamErr("google token", err)
	}
	address, err := s.Google.Address(ctx, tokens.Access)
	if err != nil {
		address = "gmail"
	}
	err = store.InTx(ctx, s.Events.DB(), func(tx pgx.Tx) error {
		_, err := tx.Exec(ctx, `
			INSERT INTO email_connections (user_id, provider, address, access, refresh, expires_at)
			VALUES ($1, 'gmail', $2, $3, $4, now() + $5 * interval '1 second')
			ON CONFLICT (user_id, provider, address) DO UPDATE SET
				access=excluded.access, refresh=excluded.refresh, expires_at=excluded.expires_at,
				status='connected', last_error=NULL`,
			user, address, s.Box.Seal([]byte(tokens.Access)), s.Box.Seal([]byte(tokens.Refresh)), max(60, tokens.ExpiresIn))
		if err != nil {
			return err
		}
		if _, err := s.Queue.Enqueue(ctx, tx, user, "sync_gmail", nil); err != nil {
			return err
		}
		_, err = events.Append(ctx, tx, user, "integration.connected", "email_connection", "", nil)
		return err
	})
	if err != nil {
		return err
	}
	s.Events.Bus().Notify(user)
	s.Queue.Wake()
	html(w, 200, connectedPage)
	return nil
}
