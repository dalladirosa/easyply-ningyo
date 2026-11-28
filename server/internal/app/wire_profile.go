package app

import "github.com/dalladirosa/easyply-ningyo/server/internal/profile"

func wireProfile(d *Deps) error {
	profile.Register(d.Router, d.Runner, d.DB, d.Box, d.Queue, d.Models)
	return nil
}
