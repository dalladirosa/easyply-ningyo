// Package events is the domain event log and its live feed. Every event is a row in
// `events`; the SSE feed always reads rows from the database, and the in-memory Bus only
// wakes waiting feeds. A missed wake therefore delays an event until the next heartbeat
// but never loses it.
package events

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"strconv"
	"sync"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

const (
	// replayPage bounds one read of the log; a feed keeps paging until caught up.
	replayPage = 500
	heartbeat  = 15 * time.Second
	// writeTimeout drops a client that stops reading, so it reconnects and replays.
	writeTimeout = 10 * time.Second
)

// Envelope is one SSE frame's data: {"seq","kind","entity_id"}.
type Envelope struct {
	Seq      int64   `json:"seq"`
	Kind     string  `json:"kind"`
	EntityID *string `json:"entity_id"`
}

// Bus wakes a user's open feeds when that user's log grows.
type Bus struct {
	mu   sync.Mutex
	subs map[string]map[chan struct{}]struct{}
}

func NewBus() *Bus {
	return &Bus{subs: map[string]map[chan struct{}]struct{}{}}
}

// subscribe returns a size-one wake channel; cancel removes it.
func (b *Bus) subscribe(user string) (wake chan struct{}, cancel func()) {
	wake = make(chan struct{}, 1)
	b.mu.Lock()
	if b.subs[user] == nil {
		b.subs[user] = map[chan struct{}]struct{}{}
	}
	b.subs[user][wake] = struct{}{}
	b.mu.Unlock()
	return wake, func() {
		b.mu.Lock()
		delete(b.subs[user], wake)
		if len(b.subs[user]) == 0 {
			delete(b.subs, user)
		}
		b.mu.Unlock()
	}
}

// Notify wakes user's feeds. Call it after the transaction that appended events commits.
func (b *Bus) Notify(user string) {
	b.mu.Lock()
	defer b.mu.Unlock()
	for wake := range b.subs[user] {
		select {
		case wake <- struct{}{}:
		default: // already pending; wakes coalesce
		}
	}
}

// Log appends events and serves the feed.
type Log struct {
	db  *pgxpool.Pool
	bus *Bus
}

func NewLog(db *pgxpool.Pool, bus *Bus) *Log {
	return &Log{db: db, bus: bus}
}

// Append writes an event with q (the pool or an open transaction) and returns its seq.
// Inside a transaction, call Bus().Notify(user) after commit.
func Append(ctx context.Context, q store.Querier, user, kind, entityKind, entityID string, payload any) (int64, error) {
	if payload == nil {
		payload = map[string]any{}
	}
	body, err := json.Marshal(payload)
	if err != nil {
		return 0, err
	}
	var seq int64
	err = q.QueryRow(ctx,
		`INSERT INTO events (user_id, kind, entity_kind, entity_id, payload)
		 VALUES ($1, $2, NULLIF($3, ''), NULLIF($4, ''), $5) RETURNING seq`,
		user, kind, entityKind, entityID, body).Scan(&seq)
	return seq, err
}

// Emit appends on the pool and wakes the user's feeds.
func (l *Log) Emit(ctx context.Context, user, kind, entityKind, entityID string, payload any) (int64, error) {
	seq, err := Append(ctx, l.db, user, kind, entityKind, entityID, payload)
	if err == nil {
		l.bus.Notify(user)
	}
	return seq, err
}

func (l *Log) Bus() *Bus { return l.bus }

// DB is the pool events are written to, for features that pair a write with an Emit.
func (l *Log) DB() *pgxpool.Pool { return l.db }

// Register mounts GET /v1/events.
func (l *Log) Register(rt *httpx.Router) {
	rt.Authed("GET /v1/events", l.feed)
}

// feed streams the caller's events after Last-Event-ID (0 when absent): first the
// back-fill, page by page, then each new event as it commits. A comment heartbeat keeps
// idle connections open and re-checks the log in case a wake was missed.
func (l *Log) feed(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	after, _ := strconv.ParseInt(r.Header.Get("Last-Event-ID"), 10, 64)
	ctx := r.Context()
	rc := http.NewResponseController(w)
	// Subscribe before the first read so an event committed during it still wakes us.
	wake, cancel := l.bus.subscribe(u.ID)
	defer cancel()

	h := w.Header()
	h.Set("Content-Type", "text/event-stream")
	h.Set("Cache-Control", "no-cache")
	h.Set("X-Accel-Buffering", "no")
	w.WriteHeader(http.StatusOK)
	if err := rc.Flush(); err != nil {
		return nil
	}

	beat := time.NewTicker(heartbeat)
	defer beat.Stop()
	for {
		// Drain everything after the cursor before waiting.
		for {
			page, err := l.page(ctx, u.ID, after)
			if err != nil {
				// Headers are sent; end the stream so the client reconnects and replays.
				return nil
			}
			for _, e := range page {
				data, _ := json.Marshal(e)
				if err := send(rc, w, fmt.Sprintf("id: %d\ndata: %s\n\n", e.Seq, data)); err != nil {
					return nil
				}
				after = e.Seq
			}
			if len(page) < replayPage {
				break
			}
		}
		select {
		case <-ctx.Done():
			return nil
		case <-wake:
		case <-beat.C:
			if err := send(rc, w, ": keep-alive\n\n"); err != nil {
				return nil
			}
		}
	}
}

func send(rc *http.ResponseController, w http.ResponseWriter, frame string) error {
	_ = rc.SetWriteDeadline(time.Now().Add(writeTimeout))
	if _, err := w.Write([]byte(frame)); err != nil {
		return err
	}
	return rc.Flush()
}

func (l *Log) page(ctx context.Context, user string, after int64) ([]Envelope, error) {
	rows, err := l.db.Query(ctx,
		`SELECT seq, kind, entity_id FROM events WHERE user_id = $1 AND seq > $2 ORDER BY seq LIMIT $3`,
		user, after, replayPage)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []Envelope
	for rows.Next() {
		var e Envelope
		if err := rows.Scan(&e.Seq, &e.Kind, &e.EntityID); err != nil {
			return nil, err
		}
		out = append(out, e)
	}
	return out, rows.Err()
}
