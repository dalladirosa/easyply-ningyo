// Package httpx is the HTTP plumbing every feature shares: a router on the standard
// ServeMux whose handlers return errors, bearer authentication, JSON in and out, and
// request logging. Every error, including unknown routes and wrong methods, is JSON.
package httpx

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"strings"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
)

// MaxJSONBody caps request bodies unless a route asks for more.
const MaxJSONBody = 1 << 20

// User is the authenticated caller.
type User struct {
	ID    string
	Email string
}

// Authenticator resolves a bearer token to its user; ErrUnauthorized when it can't.
type Authenticator interface {
	Authenticate(ctx context.Context, token string) (User, error)
}

// HandlerFunc is a handler that reports failure by returning an error.
type HandlerFunc func(w http.ResponseWriter, r *http.Request) error

// AuthedFunc additionally receives the authenticated user.
type AuthedFunc func(w http.ResponseWriter, r *http.Request, u User) error

type Router struct {
	mux  *http.ServeMux
	auth Authenticator
	log  *slog.Logger
}

func NewRouter(auth Authenticator, log *slog.Logger) *Router {
	return &Router{mux: http.NewServeMux(), auth: auth, log: log}
}

// Public registers a handler that needs no token. pattern is a ServeMux pattern with a
// method, e.g. "GET /health".
func (rt *Router) Public(pattern string, h HandlerFunc) {
	rt.handle(pattern, MaxJSONBody, h)
}

// Authed registers a handler that requires a valid bearer token.
func (rt *Router) Authed(pattern string, h AuthedFunc) {
	rt.AuthedLimit(pattern, MaxJSONBody, h)
}

// AuthedLimit is Authed with a custom body cap (uploads).
func (rt *Router) AuthedLimit(pattern string, maxBody int64, h AuthedFunc) {
	rt.handle(pattern, maxBody, func(w http.ResponseWriter, r *http.Request) error {
		u, err := rt.authenticate(r)
		if err != nil {
			return err
		}
		return h(w, r, u)
	})
}

func (rt *Router) authenticate(r *http.Request) (User, error) {
	token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
	if !ok || token == "" {
		return User{}, apperr.ErrUnauthorized
	}
	return rt.auth.Authenticate(r.Context(), token)
}

func (rt *Router) handle(pattern string, maxBody int64, h HandlerFunc) {
	rt.mux.HandleFunc(pattern, func(w http.ResponseWriter, r *http.Request) {
		r.Body = http.MaxBytesReader(w, r.Body, maxBody)
		if err := h(w, r); err != nil {
			rt.WriteError(w, r, err)
		}
	})
}

// ServeHTTP logs each request and turns the mux's plain-text 404/405 into JSON errors.
func (rt *Router) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	start := time.Now()
	sw := &statusWriter{ResponseWriter: w, status: http.StatusOK}
	h, pattern := rt.mux.Handler(r)
	if pattern == "" {
		probe := &statusWriter{ResponseWriter: discard{header: w.Header()}, status: http.StatusOK}
		h.ServeHTTP(probe, r)
		writeRouteError(sw, probe.status)
	} else {
		// ServeHTTP, not h.ServeHTTP: only the mux fills in r.PathValue.
		rt.mux.ServeHTTP(sw, r)
	}
	rt.log.LogAttrs(r.Context(), slog.LevelDebug, "request",
		slog.String("method", r.Method), slog.String("route", pattern),
		slog.Int("status", sw.status), slog.Duration("took", time.Since(start)))
}

// WriteError renders err as {"error":{"code","message"}} with its status. Server-side
// failures are logged with their detail; the client sees only the code.
func (rt *Router) WriteError(w http.ResponseWriter, r *http.Request, err error) {
	var tooBig *http.MaxBytesError
	if errors.As(err, &tooBig) {
		err = apperr.Invalid("request body over %d bytes", tooBig.Limit)
	}
	e := apperr.From(err)
	if e.Status() >= 500 {
		rt.log.Error("request failed", slog.String("method", r.Method), slog.String("path", r.URL.Path),
			slog.String("error", e.Error()))
	}
	WriteJSON(w, e.Status(), errorBody{Error: errorDetail{Code: e.Code(), Message: e.PublicMessage()}})
}

type errorBody struct {
	Error errorDetail `json:"error"`
}

type errorDetail struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

// writeRouteError renders the mux's own refusals: no such route, or a known route
// called with the wrong method.
func writeRouteError(w http.ResponseWriter, status int) {
	code, msg := "not_found", "not found"
	if status == http.StatusMethodNotAllowed {
		code, msg = "method_not_allowed", "method not allowed"
	}
	WriteJSON(w, status, errorBody{Error: errorDetail{Code: code, Message: msg}})
}

// WriteJSON writes v as the response body with status.
func WriteJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

// NoContent writes 204.
func NoContent(w http.ResponseWriter) {
	w.WriteHeader(http.StatusNoContent)
}

// DecodeJSON reads the body into v. Malformed JSON or wrong types are validation errors.
// An empty body decodes as {} so optional-field requests may omit it.
func DecodeJSON(r *http.Request, v any) error {
	err := json.NewDecoder(r.Body).Decode(v)
	switch {
	case err == nil || errors.Is(err, io.EOF):
		return nil
	default:
		var tooBig *http.MaxBytesError
		if errors.As(err, &tooBig) {
			return err
		}
		return apperr.Invalid("%v", err)
	}
}

type statusWriter struct {
	http.ResponseWriter
	status      int
	wroteHeader bool
}

func (s *statusWriter) WriteHeader(code int) {
	if !s.wroteHeader {
		s.status, s.wroteHeader = code, true
	}
	s.ResponseWriter.WriteHeader(code)
}

func (s *statusWriter) Write(b []byte) (int, error) {
	s.wroteHeader = true
	return s.ResponseWriter.Write(b)
}

// Flush keeps SSE streaming through the logging wrapper.
func (s *statusWriter) Flush() {
	if f, ok := s.ResponseWriter.(http.Flusher); ok {
		f.Flush()
	}
}

// Unwrap lets http.ResponseController reach the real writer (write deadlines on SSE).
func (s *statusWriter) Unwrap() http.ResponseWriter { return s.ResponseWriter }

// discard captures the mux's own 404/405 response without sending its text body; the
// Allow header it sets for 405 lands on the real response.
type discard struct{ header http.Header }

func (d discard) Header() http.Header         { return d.header }
func (d discard) Write(b []byte) (int, error) { return len(b), nil }
func (d discard) WriteHeader(int)             {}
