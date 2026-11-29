// Package config reads the server's settings from environment variables (documented in
// .env.example).
package config

import (
	"fmt"
	"os"
	"strconv"
	"time"
)

type Config struct {
	// DATABASE_URL: Postgres connection string.
	DatabaseURL string
	// BIND_ADDR: listen address. Loopback by default; the server is never exposed.
	BindAddr string
	// PUBLIC_URL: the URL OAuth callbacks return to.
	PublicURL string
	// AI_PROVIDER: "openai", "none" (default: no server-wide model; users connect one in
	// Agent Settings) or "fixture" (canned answers, for development and tests only).
	AIProvider string
	// AI_API_KEY / AI_MODEL: the server-wide default provider's key and model.
	AIAPIKey string
	AIModel  string
	// ALLOW_LOCAL_PROVIDERS=1 lets a custom model provider point at http or private
	// addresses (a self-hosted Ollama).
	AllowLocalProviders bool
	// ENCRYPTION_KEY: base64 of 32 bytes; seals documents, OAuth tokens and provider keys.
	EncryptionKey string
	// TOKEN_TTL_SECS: API token lifetime.
	TokenTTL time.Duration
	// LOG_FORMAT: "json" or "text".
	LogFormat string
	// GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET: Gmail OAuth; integrations are off without them.
	GoogleClientID     string
	GoogleClientSecret string
	// WORKERS: concurrent task workers.
	Workers int
	// LOCAL_BOOTSTRAP=1: read or create the encryption key and the island's API token in
	// the login Keychain (see package bootstrap). Set by the launch agent only.
	LocalBootstrap bool
}

// FromEnv reads the environment. Malformed numbers are errors, not silent defaults.
func FromEnv() (Config, error) {
	c := Config{
		DatabaseURL:         env("DATABASE_URL", "postgres://career:career@localhost:5433/career"),
		BindAddr:            env("BIND_ADDR", "127.0.0.1:8080"),
		PublicURL:           env("PUBLIC_URL", "http://localhost:8080"),
		AIProvider:          env("AI_PROVIDER", "none"),
		AIAPIKey:            os.Getenv("AI_API_KEY"),
		AIModel:             env("AI_MODEL", "gpt-4o-mini"),
		AllowLocalProviders: os.Getenv("ALLOW_LOCAL_PROVIDERS") == "1",
		EncryptionKey:       os.Getenv("ENCRYPTION_KEY"),
		LogFormat:           env("LOG_FORMAT", "text"),
		GoogleClientID:      os.Getenv("GOOGLE_CLIENT_ID"),
		GoogleClientSecret:  os.Getenv("GOOGLE_CLIENT_SECRET"),
		LocalBootstrap:      os.Getenv("LOCAL_BOOTSTRAP") == "1",
	}
	ttl, err := intEnv("TOKEN_TTL_SECS", 30*24*3600)
	if err != nil {
		return Config{}, err
	}
	c.TokenTTL = time.Duration(ttl) * time.Second
	if c.Workers, err = intEnv("WORKERS", 4); err != nil {
		return Config{}, err
	}
	if c.Workers < 1 {
		return Config{}, fmt.Errorf("WORKERS must be at least 1")
	}
	return c, nil
}

func env(key, fallback string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return fallback
}

func intEnv(key string, fallback int) (int, error) {
	v := os.Getenv(key)
	if v == "" {
		return fallback, nil
	}
	n, err := strconv.Atoi(v)
	if err != nil {
		return 0, fmt.Errorf("%s: %q is not a number", key, v)
	}
	return n, nil
}
