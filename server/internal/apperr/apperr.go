// Package apperr is the server's error model: a kind that maps to an HTTP status and a
// stable code, rendered as {"error":{"code","message"}} (see httpx.WriteError).
package apperr

import (
	"errors"
	"fmt"
	"net/http"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
)

type Kind int

const (
	Internal Kind = iota
	Unauthorized
	Forbidden
	NotFound
	Conflict
	Validation
	RateLimited
	Upstream
)

// Error is a failure the API reports. Message is shown to the client except for Internal
// and Upstream, whose detail is logged and replaced by the code.
type Error struct {
	Kind    Kind
	Message string
	Err     error
}

func (e *Error) Error() string {
	if e.Err != nil {
		return fmt.Sprintf("%s: %s: %v", e.Code(), e.Message, e.Err)
	}
	return fmt.Sprintf("%s: %s", e.Code(), e.Message)
}

func (e *Error) Unwrap() error { return e.Err }

func (e *Error) Status() int {
	switch e.Kind {
	case Unauthorized:
		return http.StatusUnauthorized
	case Forbidden:
		return http.StatusForbidden
	case NotFound:
		return http.StatusNotFound
	case Conflict:
		return http.StatusConflict
	case Validation:
		return http.StatusUnprocessableEntity
	case RateLimited:
		return http.StatusTooManyRequests
	case Upstream:
		return http.StatusBadGateway
	default:
		return http.StatusInternalServerError
	}
}

func (e *Error) Code() string {
	switch e.Kind {
	case Unauthorized:
		return "unauthorized"
	case Forbidden:
		return "forbidden"
	case NotFound:
		return "not_found"
	case Conflict:
		return "conflict"
	case Validation:
		return "validation"
	case RateLimited:
		return "rate_limited"
	case Upstream:
		return "upstream"
	default:
		return "internal"
	}
}

// PublicMessage is what the client sees.
func (e *Error) PublicMessage() string {
	switch e.Kind {
	case Internal, Upstream:
		return e.Code()
	case Unauthorized:
		return "unauthorized"
	case Forbidden:
		return "forbidden"
	case NotFound:
		return "not found"
	case RateLimited:
		return "rate limited"
	case Conflict:
		return "conflict: " + e.Message
	default:
		return "validation: " + e.Message
	}
}

func Invalid(format string, args ...any) error {
	return &Error{Kind: Validation, Message: fmt.Sprintf(format, args...)}
}

func Conflictf(format string, args ...any) error {
	return &Error{Kind: Conflict, Message: fmt.Sprintf(format, args...)}
}

func UpstreamErr(what string, err error) error {
	return &Error{Kind: Upstream, Message: what, Err: err}
}

var (
	ErrNotFound     error = &Error{Kind: NotFound}
	ErrUnauthorized error = &Error{Kind: Unauthorized}
	ErrForbidden    error = &Error{Kind: Forbidden}
)

// From turns any error into an *Error: database "no rows" is NotFound, and so is a value
// Postgres cannot parse (a malformed uuid in a path names nothing that exists); a unique
// or constraint violation is Conflict, anything unrecognised is Internal.
func From(err error) *Error {
	var e *Error
	if errors.As(err, &e) {
		return e
	}
	if errors.Is(err, pgx.ErrNoRows) {
		return &Error{Kind: NotFound, Err: err}
	}
	var pg *pgconn.PgError
	if errors.As(err, &pg) {
		switch {
		case pg.Code == "22P02": // invalid_text_representation
			return &Error{Kind: NotFound, Err: err}
		case pg.Code == "23505" || pg.ConstraintName != "":
			return &Error{Kind: Conflict, Message: "a record with that key already exists", Err: err}
		}
	}
	return &Error{Kind: Internal, Err: err}
}
