package main

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"strings"

	"github.com/dalladirosa/easyply-ningyo/server/internal/bootstrap"
	"github.com/dalladirosa/easyply-ningyo/server/internal/keychain"
)

const googleIDSuffix = ".apps.googleusercontent.com"

// googleClientCommand stores or reports the Gmail OAuth client kept in the Keychain. The
// secret is read from stdin (a hidden prompt on a terminal), never from an argument, so it
// does not reach the shell history or the process list, and it is never printed.
func googleClientCommand(ctx context.Context, args []string, kc bootstrap.Store, in *os.File, out io.Writer) error {
	if len(args) != 1 || (args[0] != "set" && args[0] != "status") {
		return errors.New("usage: career-server google-client set|status")
	}
	if args[0] == "status" {
		return googleClientStatus(ctx, kc, out)
	}
	tty := isTerminal(in)
	return googleClientSet(ctx, kc, in, out, tty, func(hidden bool) {
		if tty {
			setEcho(in, !hidden)
		}
	})
}

// googleClientSet reads the client ID, then the client secret, one per line. prompts are
// shown only on a terminal; echo(true) hides typing while the secret is read.
func googleClientSet(ctx context.Context, kc bootstrap.Store, in io.Reader, out io.Writer, prompts bool, echo func(hidden bool)) error {
	r := bufio.NewReader(in)
	ask := func(label string) (string, error) {
		if prompts {
			fmt.Fprint(out, label)
		}
		line, err := r.ReadString('\n')
		if err != nil && (!errors.Is(err, io.EOF) || line == "") {
			return "", fmt.Errorf("read %s: %w", strings.TrimSuffix(label, ": "), err)
		}
		return strings.TrimSpace(line), nil
	}
	id, err := ask("Google OAuth client ID: ")
	if err != nil {
		return err
	}
	echo(true)
	secret, err := ask("Google OAuth client secret (hidden): ")
	echo(false)
	if prompts {
		fmt.Fprintln(out)
	}
	if err != nil {
		return err
	}
	if !strings.HasSuffix(id, googleIDSuffix) || strings.ContainsAny(id, " \t\"\\") {
		return fmt.Errorf("the client ID should look like 1234-abc%s (Google Cloud console > APIs & Services > Credentials)", googleIDSuffix)
	}
	if secret == "" || strings.ContainsAny(secret, " \t\"\\") {
		return errors.New("the client secret is empty or contains whitespace, quotes or backslashes; copy it again from the console")
	}
	if err := kc.Set(ctx, bootstrap.Service, bootstrap.GoogleIDAccount, id); err != nil {
		return err
	}
	if err := kc.Set(ctx, bootstrap.Service, bootstrap.GoogleSecretAccount, secret); err != nil {
		return err
	}
	fmt.Fprintln(out, "Stored the Google OAuth client in the login Keychain. Restart the server to use it:")
	fmt.Fprintln(out, "  launchctl kickstart -k gui/$(id -u)/com.career-island.server")
	return nil
}

func googleClientStatus(ctx context.Context, kc bootstrap.Store, out io.Writer) error {
	id, err := kc.Get(ctx, bootstrap.Service, bootstrap.GoogleIDAccount)
	if errors.Is(err, keychain.ErrNotFound) {
		fmt.Fprintln(out, "no Google OAuth client in the Keychain; run `career-server google-client set`")
		return nil
	}
	if err != nil {
		return err
	}
	_, err = kc.Get(ctx, bootstrap.Service, bootstrap.GoogleSecretAccount)
	if errors.Is(err, keychain.ErrNotFound) {
		fmt.Fprintf(out, "client ID %s is stored but the client secret is missing; run `career-server google-client set`\n", id)
		return nil
	}
	if err != nil {
		return err
	}
	fmt.Fprintf(out, "Google OAuth client stored in the Keychain: %s (secret not shown)\n", id)
	return nil
}

func isTerminal(f *os.File) bool {
	fi, err := f.Stat()
	return err == nil && fi.Mode()&os.ModeCharDevice != 0
}

// setEcho turns terminal echo on or off with stty, so typing the secret stays invisible.
func setEcho(tty *os.File, on bool) {
	arg := "-echo"
	if on {
		arg = "echo"
	}
	cmd := exec.Command("/bin/stty", arg)
	cmd.Stdin = tty
	_ = cmd.Run()
}
