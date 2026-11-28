// Package keychain reads and writes generic passwords in the user's login Keychain via
// /usr/bin/security. Secrets are written over stdin (`security -i`), never as arguments,
// so they don't appear in the process list.
package keychain

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os/exec"
	"strings"
	"time"
)

// ErrNotFound means no item exists for the service and account.
var ErrNotFound = errors.New("keychain item not found")

const timeout = 10 * time.Second

// errItemNotFound is security's exit status for errSecItemNotFound.
const errItemNotFound = 44

// Get returns the password stored for service/account.
func Get(ctx context.Context, service, account string) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	var stdout, stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, "/usr/bin/security", "find-generic-password", "-s", service, "-a", account, "-w")
	cmd.Stdout, cmd.Stderr = &stdout, &stderr
	if err := cmd.Run(); err != nil {
		var exit *exec.ExitError
		if errors.As(err, &exit) && exit.ExitCode() == errItemNotFound {
			return "", ErrNotFound
		}
		return "", fmt.Errorf("keychain read %s/%s: %v: %s", service, account, err, strings.TrimSpace(stderr.String()))
	}
	return strings.TrimRight(stdout.String(), "\n"), nil
}

// Set stores (or replaces) the password for service/account. -A lets the island app read
// it without a Keychain prompt; it is the same user's login Keychain either way.
func Set(ctx context.Context, service, account, password string) error {
	if strings.ContainsAny(password, "\"\\\n") || strings.ContainsAny(service+account, "\"\\\n ") {
		return errors.New("keychain: value contains characters this writer does not quote")
	}
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	var stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, "/usr/bin/security", "-i")
	cmd.Stdin = strings.NewReader(fmt.Sprintf("add-generic-password -U -A -s %s -a %s -w \"%s\"\n", service, account, password))
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil || stderr.Len() > 0 {
		return fmt.Errorf("keychain write %s/%s: %v %s", service, account, err, strings.TrimSpace(stderr.String()))
	}
	return nil
}
