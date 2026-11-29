package gmail

import (
	"context"
	"encoding/base64"
	"net/url"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

// List returns one page of the latest 50 inbox messages, including Google's history cursor when present.
func (c *Client) List(ctx context.Context, access string) ([]string, *string, error) {
	var page struct {
		Messages []struct {
			ID string `json:"id"`
		} `json:"messages"`
		HistoryID *string `json:"historyId"`
	}
	if err := c.get(ctx, c.APIURL+"/messages?maxResults=50&labelIds=INBOX", access, &page); err != nil {
		return nil, nil, err
	}
	ids := make([]string, 0, len(page.Messages))
	for _, m := range page.Messages {
		if m.ID != "" {
			ids = append(ids, m.ID)
		}
	}
	return ids, page.HistoryID, nil
}

type Message struct {
	ExternalID, ThreadID, Sender, Subject, Snippet, Body string
	ReceivedAt                                           *time.Time
}
type mimePart struct {
	MimeType string                         `json:"mimeType"`
	Headers  []struct{ Name, Value string } `json:"headers"`
	Body     struct {
		Data *string `json:"data"`
	} `json:"body"`
	Parts []mimePart `json:"parts"`
}

func (c *Client) Fetch(ctx context.Context, access, id string) (Message, error) {
	var m struct {
		ID, ThreadID, Snippet, InternalDate string
		Payload                             mimePart
	}
	if err := c.get(ctx, c.APIURL+"/messages/"+url.PathEscape(id)+"?format=full", access, &m); err != nil {
		return Message{}, err
	}
	msg := Message{ExternalID: m.ID, ThreadID: m.ThreadID, Snippet: m.Snippet, Body: bodyText(&m.Payload)}
	for _, h := range m.Payload.Headers {
		switch {
		case msg.Sender == "" && strings.EqualFold(h.Name, "From"):
			msg.Sender = h.Value
		case msg.Subject == "" && strings.EqualFold(h.Name, "Subject"):
			msg.Subject = h.Value
		}
	}
	if ms, err := strconv.ParseInt(m.InternalDate, 10, 64); err == nil {
		t := time.UnixMilli(ms).UTC()
		msg.ReceivedAt = &t
	}
	return msg, nil
}

// Single-part bodies are returned verbatim. Multipart mail contributes only its text/plain parts.
func bodyText(p *mimePart) string {
	if p.Body.Data != nil {
		if b, err := base64.RawURLEncoding.DecodeString(*p.Body.Data); err == nil && utf8.Valid(b) {
			return string(b)
		}
	}
	var out strings.Builder
	var collect func([]mimePart)
	collect = func(parts []mimePart) {
		for i := len(parts) - 1; i >= 0; i-- {
			part := &parts[i]
			if part.MimeType == "text/plain" && part.Body.Data != nil {
				if b, err := base64.RawURLEncoding.DecodeString(*part.Body.Data); err == nil && utf8.Valid(b) {
					out.Write(b)
				}
			}
			collect(part.Parts)
		}
	}
	collect(p.Parts)
	return out.String()
}
