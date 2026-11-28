package app

import (
	"github.com/dalladirosa/easyply-ningyo/server/internal/evaluate"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/snapshot"
	"github.com/dalladirosa/easyply-ningyo/server/internal/sources"
)

func wirePipeline(d *Deps) error {
	jobs.Register(d.Router, d.DB, d.Events, d.Queue)
	snapshot.Register(d.Router, d.DB, d.Events, d.Queue)
	boards := sources.New(d.DB, d.Events, d.Queue)
	boards.Mount(d.Router)
	d.Runner.Handle("discovery", boards.Discover)
	d.Runner.Handle("fetch_job:", boards.FetchJob)
	d.Runner.Handle("evaluate:", evaluate.New(d.DB, d.Events, d.Queue, d.Models).Run)
	return nil
}
