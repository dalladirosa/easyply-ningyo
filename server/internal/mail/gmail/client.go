// Package gmail implements the Google OAuth flow and read-only inbox access.
package gmail

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"
)

// Client fixes the remote endpoints at construction. Credentials are never included in errors.
type Client struct {
	AuthURL, TokenURL, UserInfoURL, RevokeURL, APIURL string
	clientID, clientSecret, callbackURL               string
	http                                              *http.Client
}

func New(clientID, clientSecret, publicURL string) *Client {
	return &Client{
		AuthURL:     "https://accounts.google.com/o/oauth2/v2/auth",
		TokenURL:    "https://oauth2.googleapis.com/token",
		UserInfoURL: "https://openidconnect.googleapis.com/v1/userinfo",
		RevokeURL:   "https://oauth2.googleapis.com/revoke",
		APIURL:      "https://gmail.googleapis.com/gmail/v1/users/me",
		clientID:    clientID, clientSecret: clientSecret,
		callbackURL: publicURL + "/v1/integrations/gmail/callback",
		http: &http.Client{Timeout: 15 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		}},
	}
}

func (c *Client) AuthorizeURL(state, challenge string) string {
	q := url.Values{
		"client_id": {c.clientID}, "redirect_uri": {c.callbackURL}, "response_type": {"code"},
		"scope": {"openid email https://www.googleapis.com/auth/gmail.readonly"}, "access_type": {"offline"},
		"prompt": {"consent"}, "state": {state}, "code_challenge": {challenge}, "code_challenge_method": {"S256"},
	}
	return c.AuthURL + "?" + q.Encode()
}

// ErrInvalidGrant means reauthorization is required; retrying with the same refresh token cannot help.
var ErrInvalidGrant = errors.New("google token: invalid_grant")

type Tokens struct {
	Access    string `json:"access_token"`
	Refresh   string `json:"refresh_token"`
	ExpiresIn int64  `json:"expires_in"`
}

func (c *Client) Exchange(ctx context.Context, code, verifier string) (Tokens, error) {
	return c.tokens(ctx, url.Values{"code": {code}, "grant_type": {"authorization_code"}, "code_verifier": {verifier}, "redirect_uri": {c.callbackURL}})
}

func (c *Client) Refresh(ctx context.Context, refresh string) (Tokens, error) {
	return c.tokens(ctx, url.Values{"refresh_token": {refresh}, "grant_type": {"refresh_token"}})
}

func (c *Client) tokens(ctx context.Context, form url.Values) (Tokens, error) {
	form.Set("client_id", c.clientID)
	form.Set("client_secret", c.clientSecret)
	resp, err := c.request(ctx, c.TokenURL, form, "")
	if err != nil {
		return Tokens{}, err
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 != 2 {
		var failure struct {
			Error string `json:"error"`
		}
		_ = json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&failure)
		if failure.Error == "invalid_grant" {
			return Tokens{}, ErrInvalidGrant
		}
		return Tokens{}, fmt.Errorf("google token: HTTP %d", resp.StatusCode)
	}
	var t Tokens
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&t); err != nil || t.Access == "" {
		return Tokens{}, errors.New("google token: invalid response")
	}
	return t, nil
}

func (c *Client) Address(ctx context.Context, access string) (string, error) {
	var info struct {
		Email string `json:"email"`
	}
	if err := c.get(ctx, c.UserInfoURL, access, &info); err != nil {
		return "", err
	}
	if info.Email == "" {
		return "", errors.New("gmail userinfo: no email")
	}
	return info.Email, nil
}

func (c *Client) Revoke(ctx context.Context, access string) error {
	resp, err := c.request(ctx, c.RevokeURL, url.Values{"token": {access}}, "")
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 != 2 {
		return fmt.Errorf("google revoke: HTTP %d", resp.StatusCode)
	}
	return nil
}

func (c *Client) get(ctx context.Context, endpoint, access string, dst any) error {
	resp, err := c.request(ctx, endpoint, nil, access)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 != 2 {
		return fmt.Errorf("gmail: HTTP %d", resp.StatusCode)
	}
	// Gmail caps a message at 25 MB; anything larger is not a Gmail response.
	if err := json.NewDecoder(io.LimitReader(resp.Body, 32<<20)).Decode(dst); err != nil {
		return errors.New("gmail: invalid response")
	}
	return nil
}

func (c *Client) request(ctx context.Context, endpoint string, form url.Values, access string) (*http.Response, error) {
	method := http.MethodGet
	var body io.Reader
	if form != nil {
		method = http.MethodPost
		body = strings.NewReader(form.Encode())
	}
	req, err := http.NewRequestWithContext(ctx, method, endpoint, body)
	if err != nil {
		return nil, err
	}
	if form != nil {
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	}
	if access != "" {
		req.Header.Set("Authorization", "Bearer "+access)
	}
	return c.http.Do(req)
}
