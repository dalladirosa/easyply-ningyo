package periodic

import (
	"context"
	"encoding/xml"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"strconv"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5"
)

// refreshFX fetches a global feed once per UTC day. Other users' tasks don't wait for an
// in-flight request. A fetch, parse or write failure rolls back the entire refresh.
func (m maintenance) refreshFX(ctx context.Context, _ *work.Task) error {
	return store.InTx(ctx, m.log.DB(), func(tx pgx.Tx) error {
		var locked bool
		if err := tx.QueryRow(ctx, `SELECT pg_try_advisory_xact_lock(905526,1)`).Scan(&locked); err != nil || !locked {
			return err
		}
		var current bool
		if err := tx.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM fx_rates WHERE fetched_at>=date_trunc('day',now(),'UTC'))`).Scan(&current); err != nil || current {
			return err
		}
		ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
		defer cancel()
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, m.fxURL, nil)
		if err != nil {
			return err
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			return err
		}
		defer resp.Body.Close()
		if resp.StatusCode/100 != 2 {
			return fmt.Errorf("ECB: HTTP %d", resp.StatusCode)
		}
		rates, err := readRates(resp.Body)
		if err != nil {
			return err
		}
		for currency, rate := range rates {
			if _, err := tx.Exec(ctx, `INSERT INTO fx_rates(currency,rate) VALUES ($1,$2) ON CONFLICT(currency) DO UPDATE SET rate=excluded.rate,fetched_at=now()`, currency, rate); err != nil {
				return err
			}
		}
		return nil
	})
}

func readRates(r io.Reader) (map[string]float64, error) {
	d := xml.NewDecoder(r)
	rates := make(map[string]float64)
	for {
		tok, err := d.Token()
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, err
		}
		e, ok := tok.(xml.StartElement)
		if !ok || e.Name.Local != "Cube" {
			continue
		}
		var code, raw string
		for _, a := range e.Attr {
			switch a.Name.Local {
			case "currency":
				code = a.Value
			case "rate":
				raw = a.Value
			}
		}
		if code == "" && raw == "" {
			continue
		}
		rate, err := strconv.ParseFloat(raw, 64)
		if err != nil || len(code) != 3 || rate <= 0 || math.IsInf(rate, 0) || math.IsNaN(rate) {
			return nil, errors.New("ECB: invalid exchange rate")
		}
		rates[code] = rate
	}
	if len(rates) == 0 {
		return nil, errors.New("ECB: no rates in response")
	}
	return rates, nil
}
