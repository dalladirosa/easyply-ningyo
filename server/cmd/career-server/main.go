// Command career-server is the local Career Island server: HTTP API, background workers
// and migrations.
//
//	career-server serve                    run until SIGINT/SIGTERM
//	career-server migrate                  apply pending migrations
//	career-server migrations               list migrations and their state
//	career-server create-user -email ADDR  create an account; prints its API token
//	career-server google-client set        store the Gmail OAuth client in the Keychain
//	career-server google-client status     say whether the Keychain holds it (never prints the secret)
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log/slog"
	"os"
	"os/signal"
	"syscall"

	"github.com/dalladirosa/easyply-ningyo/server/internal/app"
	"github.com/dalladirosa/easyply-ningyo/server/internal/auth"
	"github.com/dalladirosa/easyply-ningyo/server/internal/bootstrap"
	"github.com/dalladirosa/easyply-ningyo/server/internal/config"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "career-server:", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	if len(args) == 0 {
		return errors.New("usage: career-server serve|migrate|migrations|create-user -email ADDR|google-client set|status")
	}
	cfg, err := config.FromEnv()
	if err != nil {
		return err
	}
	// Logs go to stderr; stdout carries command output (create-user's token).
	var handler slog.Handler = slog.NewTextHandler(os.Stderr, nil)
	if cfg.LogFormat == "json" {
		handler = slog.NewJSONHandler(os.Stderr, nil)
	}
	log := slog.New(handler)
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	switch args[0] {
	case "serve":
		// After a reboot Postgres (Docker) may come up well after the login-time launch
		// agent: wait for it instead of exiting into launchd's restart loop.
		if err := store.WaitReady(ctx, cfg.DatabaseURL, log, store.DefaultBackoff); err != nil {
			if ctx.Err() != nil {
				log.Info("stopped while waiting for Postgres")
				return nil
			}
			return err
		}
		if cfg.LocalBootstrap {
			if err := localBootstrap(ctx, &cfg); err != nil {
				return fmt.Errorf("local bootstrap: %w", err)
			}
		}
		a, err := app.New(ctx, cfg, log)
		if err != nil {
			return err
		}
		defer a.Close()
		return a.Run(ctx)
	case "migrate", "migrations":
		db, err := store.Open(ctx, cfg.DatabaseURL)
		if err != nil {
			return err
		}
		defer db.Close()
		if args[0] == "migrate" {
			return store.Migrate(ctx, db)
		}
		return store.Migrations(ctx, db)
	case "create-user":
		fs := flag.NewFlagSet("create-user", flag.ContinueOnError)
		email := fs.String("email", "", "account email (unique)")
		if err := fs.Parse(args[1:]); err != nil {
			return err
		}
		if *email == "" {
			return errors.New("create-user: -email is required")
		}
		db, err := store.Open(ctx, cfg.DatabaseURL)
		if err != nil {
			return err
		}
		defer db.Close()
		if err := store.Migrate(ctx, db); err != nil {
			return err
		}
		token, err := auth.New(db, cfg.TokenTTL).CreateUser(ctx, *email)
		if err != nil {
			return err
		}
		fmt.Println(token)
		return nil
	case "google-client":
		return googleClientCommand(ctx, args[1:], bootstrap.Keychain{}, os.Stdin, os.Stdout)
	default:
		return fmt.Errorf("unknown command %q", args[0])
	}
}

// localBootstrap fills in the encryption key from the Keychain (creating it for an empty
// database), the Gmail OAuth client, and makes sure the island app's Keychain token works.
func localBootstrap(ctx context.Context, cfg *config.Config) error {
	db, err := store.Open(ctx, cfg.DatabaseURL)
	if err != nil {
		return err
	}
	defer db.Close()
	if err := store.Migrate(ctx, db); err != nil {
		return err
	}
	if cfg.EncryptionKey == "" {
		if cfg.EncryptionKey, err = bootstrap.EncryptionKey(ctx, db, bootstrap.Keychain{}); err != nil {
			return err
		}
	}
	// Gmail is optional: an unreadable Keychain must not keep the rest of the server down.
	var gerr error
	cfg.GoogleClientID, cfg.GoogleClientSecret, gerr = bootstrap.GoogleClient(ctx, bootstrap.Keychain{},
		cfg.GoogleClientID, cfg.GoogleClientSecret)
	if gerr != nil {
		slog.Warn("could not read the Google OAuth client from the Keychain; Gmail stays off", "error", gerr)
	}
	path, err := bootstrap.TokenFile()
	if err != nil {
		return err
	}
	return bootstrap.EnsureToken(ctx, db, path)
}
