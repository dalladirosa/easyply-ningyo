package profile

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/jackc/pgx/v5"
	"io"
	"mime"
	"net/http"
)

const maxDocument = 10 << 20

func (s *service) listDocs(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	rows, err := s.db.Query(r.Context(), `SELECT id::text,filename,content_type,byte_len FROM source_documents WHERE user_id=$1 ORDER BY created_at`, u.ID)
	if err != nil {
		return err
	}
	docs, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.Document, error) {
		var d apigen.Document
		err := row.Scan(&d.ID, &d.Filename, &d.ContentType, &d.ByteLen)
		return d, err
	})
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Documents{Documents: docs})
	return nil
}

func (s *service) uploadDoc(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	reader, err := r.MultipartReader()
	if err != nil {
		http.Error(w, "Invalid `boundary` for `multipart/form-data` request", http.StatusBadRequest)
		return nil
	}
	ct := "application/octet-stream"
	var data []byte
	var reply apigen.UploadedDocument
	for {
		p, err := reader.NextRawPart()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return apperr.Invalid("multipart: Error parsing `multipart/form-data` request")
		}
		if p.FormName() != "file" {
			continue
		}
		_, params, _ := mime.ParseMediaType(p.Header.Get("Content-Disposition"))
		filename, ok := params["filename"]
		if !ok {
			filename = "document"
		}
		reply.Document.Filename = filename
		if media := p.Header.Get("Content-Type"); media != "" {
			ct = media
		}
		data, err = io.ReadAll(p)
		if err != nil {
			return apperr.Invalid("read: Error parsing `multipart/form-data` request")
		}
	}
	if data == nil {
		return apperr.Invalid("missing `file` part")
	}
	if len(data) > maxDocument {
		return apperr.Invalid("document over 10MB")
	}
	digest := sha256.Sum256(data)
	err = s.db.QueryRow(r.Context(), `INSERT INTO source_documents(user_id,filename,content_type,blob,byte_len,sha256)
 VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT (user_id,sha256) DO UPDATE SET filename=EXCLUDED.filename RETURNING id::text`, u.ID, reply.Document.Filename, ct, s.box.Seal(data), len(data), hex.EncodeToString(digest[:])).Scan(&reply.Document.ID)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 201, reply)
	return nil
}

func (s *service) plaintext(ctx context.Context, user, id string) (name, contentType string, plain []byte, err error) {
	var blob []byte
	err = s.db.QueryRow(ctx, `SELECT filename,content_type,blob FROM source_documents WHERE user_id=$1 AND id=$2`, user, id).Scan(&name, &contentType, &blob)
	if err != nil {
		return
	}
	plain, err = s.box.Open(blob)
	return
}

func (s *service) downloadDoc(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	_, ct, data, err := s.plaintext(r.Context(), u.ID, r.PathValue("id"))
	if err != nil {
		return err
	}
	// The stored type came from the uploader: never let a browser render it as a page here.
	w.Header().Set("Content-Type", ct)
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Disposition", "attachment")
	w.WriteHeader(200)
	_, err = w.Write(data)
	return err
}

func (s *service) deleteDoc(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	res, err := s.db.Exec(r.Context(), `DELETE FROM source_documents WHERE user_id=$1 AND id=$2`, u.ID, r.PathValue("id"))
	if err != nil {
		return err
	}
	if res.RowsAffected() == 0 {
		return apperr.ErrNotFound
	}
	httpx.NoContent(w)
	return nil
}
