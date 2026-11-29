// Package notify records user notifications (the island's alerts) and announces each
// one on the event feed.
package notify

import (
	"context"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// Notification is one alert. EntityKind/EntityID point at what it is about ("" for none).
type Notification struct {
	Kind       string
	Title      string
	Body       string
	Priority   int
	EntityKind string
	EntityID   string
}

// Append inserts the notification and its `notification` event with q, so both commit
// with the caller's transaction. Call log.Bus().Notify(user) after commit. Returns its id.
func Append(ctx context.Context, q store.Querier, user string, n Notification) (string, error) {
	var id string
	err := q.QueryRow(ctx,
		`INSERT INTO notifications (user_id, kind, title, body, priority, entity_kind, entity_id)
		 VALUES ($1, $2, $3, $4, $5, NULLIF($6, ''), NULLIF($7, '')) RETURNING id::text`,
		user, n.Kind, n.Title, n.Body, n.Priority, n.EntityKind, n.EntityID).Scan(&id)
	if err != nil {
		return "", err
	}
	_, err = events.Append(ctx, q, user, "notification", n.EntityKind, n.EntityID,
		map[string]any{"id": id, "kind": n.Kind, "title": n.Title, "priority": n.Priority})
	return id, err
}

// Send is Append in its own transaction, waking the user's event feeds afterwards.
func Send(ctx context.Context, log *events.Log, user string, n Notification) (string, error) {
	var id string
	err := store.InTx(ctx, log.DB(), func(tx pgx.Tx) error {
		var err error
		id, err = Append(ctx, tx, user, n)
		return err
	})
	if err != nil {
		return "", err
	}
	log.Bus().Notify(user)
	return id, nil
}
