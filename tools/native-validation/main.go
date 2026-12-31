// Command native-validation checks saved plate archives and their reopened STEP exports
package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	_ "embed"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"
	"time"
)

//go:embed PlateValidation/plan.json
var planJSON []byte

type state struct {
	Name                     string
	Width, Thickness, Fillet float64
}

func plan() []state {
	var steps []state
	if err := json.Unmarshal(planJSON, &steps); err != nil {
		panic(err)
	}
	return steps
}

type application struct {
	name, ext, source, input string
	offset                   float64
}

func appFor(name, pack string) (application, error) {
	source := filepath.Join(pack, "source")
	app := application{name: name, offset: 1}
	switch name {
	case "fusion":
		app.ext = "f3d"
	case "inventor":
		app.ext = "ipt"
		source = filepath.Join(source, name)
	case "solidworks":
		app.ext = "SLDPRT"
		app.offset = 0
		source = filepath.Join(source, name)
	case "freecad":
		app.ext = "FCStd"
	default:
		return application{}, fmt.Errorf("unknown app %q", name)
	}
	app.input = filepath.Join(pack, "plate."+app.ext)
	app.source = filepath.Join(source, "plate.fcad")
	return app, nil
}

type runner struct {
	application
	dir, cli, oracle, python, selection string
}

type reopened struct {
	Name string             `json:"name"`
	MM   map[string]float64 `json:"reopened_mm"`
}

type nativeEvidence struct {
	Schema                int
	Stage                 string
	ProgressWritesSkipped int `json:"progress_writes_skipped,omitempty"`
	App, Version, Error   string
	Native                bool `json:"native_app_run"`
	OK                    bool
	States                []reopened
	Hashes                map[string]string `json:"sha256"`
}

type report struct {
	Schema  int      `json:"schema"`
	App     string   `json:"app"`
	Native  bool     `json:"native_app_run"`
	Version string   `json:"native_version,omitempty"`
	OK      bool     `json:"ok"`
	Error   string   `json:"error,omitempty"`
	States  []result `json:"states"`
}

type result struct {
	Name  string      `json:"name"`
	Rule  string      `json:"source_corner_clearance"`
	Saved measurement `json:"saved"`
	STEP  measurement `json:"step"`
}

func digest(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	n, err := io.Copy(h, f)
	if err != nil {
		return "", err
	}
	if n == 0 {
		return "", fmt.Errorf("%s is empty", filepath.Base(path))
	}
	return fmt.Sprintf("%x", h.Sum(nil)), nil
}

// encoding/json otherwise merges repeated objects and accepts the last scalar.
func uniqueFields(d *json.Decoder) error {
	tok, err := d.Token()
	if err != nil {
		return err
	}
	if tok != json.Delim('{') && tok != json.Delim('[') {
		return nil
	}
	var seen []string
	for d.More() {
		if tok == json.Delim('{') {
			key, err := d.Token()
			if err != nil {
				return err
			}
			name := key.(string)
			// Match encoding/json's Unicode case folding for struct fields.
			for _, prev := range seen {
				if strings.EqualFold(prev, name) {
					return fmt.Errorf("duplicate native field %q", name)
				}
			}
			seen = append(seen, name)
		}
		if err := uniqueFields(d); err != nil {
			return err
		}
	}
	_, err = d.Token()
	return err
}

func (r runner) evidence(out *report) error {
	var e nativeEvidence
	data, err := os.ReadFile(filepath.Join(r.dir, "native.json"))
	if err != nil {
		return err
	}
	d := json.NewDecoder(bytes.NewReader(data))
	d.DisallowUnknownFields()
	if err = d.Decode(&e); err != nil {
		return err
	}
	if _, err = d.Token(); err != io.EOF {
		return errors.New("trailing native evidence")
	}
	if err = uniqueFields(json.NewDecoder(bytes.NewReader(data))); err != nil {
		return err
	}
	if e.Schema != 2 || e.App != r.name || !e.Native || strings.TrimSpace(e.Version) == "" {
		return errors.New("missing or incompatible native app evidence")
	}
	if !e.OK || e.Error != "" {
		return fmt.Errorf("native workflow failed: %s", e.Error)
	}
	if e.Stage != "" && e.Stage != "complete" {
		return fmt.Errorf("unfinished native stage %q", e.Stage)
	}
	steps := plan()
	if len(e.States) != len(steps) {
		return errors.New("incomplete native workflow")
	}
	for i, s := range steps {
		row := e.States[i]
		if row.Name != s.Name {
			return fmt.Errorf("expected reopen of %s, got %s", s.Name, row.Name)
		}
		for _, param := range []struct {
			key  string
			want float64
		}{{"width", s.Width}, {"depth", 40}, {"thickness", s.Thickness}, {"fillet", s.Fillet}, {"half", s.Width / 2}, {"rounding", s.Fillet}} {
			got, ok := row.MM[param.key]
			if !ok {
				return fmt.Errorf("%s missing reopened %s", s.Name, param.key)
			}
			if !near(got, param.want) {
				return fmt.Errorf("%s reopened %s: got %g, want %g mm", s.Name, param.key, got, param.want)
			}
		}
		if len(row.MM) != 6 {
			return fmt.Errorf("%s unexpected reopened parameters", s.Name)
		}
	}
	if err := r.checkFiles(steps, e.Hashes); err != nil {
		return err
	}
	out.Native = true
	out.Version = e.Version
	return nil
}

func (r runner) checkFiles(steps []state, hashes map[string]string) error {
	input, err := digest(r.input)
	if err != nil {
		return err
	}
	type artifact struct {
		state
		ext string
	}
	files := []artifact{{state{Name: "input"}, r.ext}}
	for _, s := range steps {
		files = append(files, artifact{s, r.ext}, artifact{s, "step"})
	}
	seen := map[string]artifact{}
	for i, file := range files {
		name := file.Name + "." + file.ext
		sum, err := digest(filepath.Join(r.dir, name))
		if err != nil {
			return err
		}
		if hashes[name] != sum {
			return fmt.Errorf("%s: missing or mismatched SHA-256", name)
		}

		if i == 0 {
			if sum != input {
				return errors.New("input SHA-256 differs from original pack")
			}
			continue
		}
		if sum == input {
			return fmt.Errorf("%s is byte-identical to the pack input", name)
		}
		if prev, ok := seen[sum]; ok && (file.ext != prev.ext || file.Width != prev.Width || file.Thickness != prev.Thickness || file.Fillet != prev.Fillet) {
			return fmt.Errorf("%s reuses incompatible %s.%s", name, prev.Name, prev.ext)
		}
		seen[sum] = file
	}
	if len(hashes) != len(files) {
		return errors.New("unexpected files in SHA-256 manifest")
	}
	return nil
}

func (r runner) verify(out *report, native bool) error {
	if native {
		if err := r.evidence(out); err != nil {
			return err
		}
	}
	temp, err := os.MkdirTemp("", "plate-readback-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(temp)
	for _, s := range plan() {
		rule, err := r.checkRule(s)
		if err != nil {
			return fmt.Errorf("%s source: %w", s.Name, err)
		}
		row := result{Name: s.Name, Rule: rule}
		for _, file := range []struct {
			ext   string
			value *measurement
		}{{r.ext, &row.Saved}, {"step", &row.STEP}} {
			name := s.Name + "." + file.ext
			m, err := r.measure(s, filepath.Join(r.dir, name), filepath.Join(temp, name+".step"), file.ext)
			if err != nil {
				return fmt.Errorf("%s: %w", name, err)
			}
			*file.value = m
		}
		out.States = append(out.States, row)
	}
	return nil
}

// The Fusion add-in takes one request at a time and publishes native.json atomically
func (r runner) fusion(timeout time.Duration) error {
	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	request := filepath.Join(home, ".feruscad-plate-request")
	lock := request + ".lock"
	if err = os.Mkdir(lock, 0700); err != nil {
		return fmt.Errorf("Fusion request busy: %w", err)
	}
	defer os.Remove(lock)
	data, err := os.ReadFile(r.input)
	if err != nil {
		return err
	}
	if err = os.Mkdir(r.dir, 0700); err != nil {
		return err
	}
	if err = os.WriteFile(filepath.Join(r.dir, "input.f3d"), data, 0600); err != nil {
		return err
	}
	tmp := filepath.Join(lock, "request")
	if err = os.WriteFile(tmp, []byte(r.dir), 0600); err != nil {
		return err
	}
	defer os.Remove(tmp)
	if err = os.Rename(tmp, request); err != nil {
		return err
	}
	defer os.Remove(request)
	deadline := time.NewTimer(timeout)
	defer deadline.Stop()
	tick := time.NewTicker(time.Second)
	defer tick.Stop()
	for {
		select {
		case <-ctx.Done():
			return errors.New("Fusion wait interrupted")
		case <-deadline.C:
			return errors.New("Fusion timed out, check the PlateValidation add-in and active dialogs")
		case <-tick.C:
		}
		_, err = os.Stat(filepath.Join(r.dir, "native.json"))
		if err == nil {
			return nil
		}
		if !os.IsNotExist(err) {
			return err
		}
	}
}

func run(out *report, args []string) error {
	flags := flag.NewFlagSet("native-validation", flag.ContinueOnError)
	mode := flags.String("mode", "offline", "offline, native (requires native.json), or fusion (run add-in and verify)")
	app := flags.String("app", "fusion", "fusion, inventor, solidworks or freecad")
	pack := flags.String("pack", "", "existing test pack root")
	folder := flags.String("dir", "", "evidence directory, new for Fusion automation")
	cli := flags.String("cli", "feruscad", "FerusCAD executable")
	oracle := flags.String("oracle", "", "optional tools/fidelity/oracle.py")
	python := flags.String("python", "python3", "interpreter for the OCP oracle")
	selectID := flags.String("select", "", "FreeCAD final solid ID for documents with history")
	timeout := flags.Duration("timeout", 10*time.Minute, "Fusion response timeout")
	if err := flags.Parse(args); err != nil {
		return err
	}
	out.App = *app
	if *folder == "" || *pack == "" || flags.NArg() != 0 {
		return errors.New("provide -pack and -dir, see -help")
	}
	a, err := appFor(*app, *pack)
	if err != nil {
		return err
	}
	dir, err := filepath.Abs(*folder)
	if err != nil {
		return err
	}
	if *selectID != "" && (a.name != "freecad" || !strings.HasPrefix(*selectID, "body-")) {
		return errors.New("-select needs a FreeCAD body ID")
	}
	r := runner{a, dir, *cli, *oracle, *python, *selectID}
	switch *mode {
	case "fusion":
		if a.name != "fusion" {
			return errors.New("Fusion automation requires -app fusion")
		}
		if err = r.fusion(*timeout); err != nil {
			return err
		}
	case "offline", "native":
	default:
		return errors.New("unknown mode")
	}
	return r.verify(out, *mode != "offline")
}

func main() {
	out := report{Schema: 1}
	err := run(&out, os.Args[1:])
	if errors.Is(err, flag.ErrHelp) {
		return
	}
	out.OK = err == nil
	if err != nil {
		out.Error = err.Error()
	}
	encoder := json.NewEncoder(os.Stdout)
	encoder.SetIndent("", "  ")
	if err := encoder.Encode(out); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if !out.OK {
		os.Exit(1)
	}
}
