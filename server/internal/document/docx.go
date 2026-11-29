package document

import (
	"archive/zip"
	"bytes"
	"encoding/xml"
	"errors"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"io"
	"strings"
)

const maxDocumentXML = 16 << 20

func docx(data []byte) (string, error) {
	z, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		return "", apperr.Invalid("docx: %v", err)
	}
	for _, f := range z.File {
		if f.Name != "word/document.xml" {
			continue
		}
		if f.UncompressedSize64 > maxDocumentXML {
			return "", apperr.Invalid("docx document.xml too large")
		}
		rc, err := f.Open()
		if err != nil {
			return "", apperr.Invalid("docx read: %v", err)
		}
		defer rc.Close()
		return wordText(rc)
	}
	return "", apperr.Invalid("docx has no document.xml")
}

func wordText(r io.Reader) (string, error) {
	limited := &io.LimitedReader{R: r, N: maxDocumentXML + 1}
	d := xml.NewDecoder(limited)
	var out strings.Builder
	inText := false
	for {
		tok, err := d.Token()
		if limited.N == 0 {
			return "", apperr.Invalid("docx document.xml too large")
		}
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return "", apperr.Invalid("docx read: %v", err)
		}
		switch t := tok.(type) {
		case xml.StartElement:
			if !wordNamespace(t.Name.Space) {
				continue
			}
			switch t.Name.Local {
			case "t":
				inText = true
			case "tab":
				out.WriteByte('\t')
			case "br", "cr":
				out.WriteByte('\n')
			}
		case xml.EndElement:
			if !wordNamespace(t.Name.Space) {
				continue
			}
			switch t.Name.Local {
			case "p":
				out.WriteByte('\n')
			case "t":
				inText = false
			}
		case xml.CharData:
			if inText {
				out.Write(t)
			}
		}
	}
	return strings.TrimSuffix(out.String(), "\n"), nil
}

func wordNamespace(ns string) bool {
	return ns == "http://schemas.openxmlformats.org/wordprocessingml/2006/main" || ns == "http://purl.oclc.org/ooxml/wordprocessingml/main"
}
