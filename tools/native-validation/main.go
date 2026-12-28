// Command native-validation checks saved plate archives and their reopened STEP exports
package main

import (
	_ "embed"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strings"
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
	name, ext, source string
	offset            float64
}

func appFor(name, pack string) (application, error) {
	source := filepath.Join(pack, "source")
	switch name {
	case "fusion":
		return application{name, "f3d", filepath.Join(source, "plate.fcad"), 1}, nil
	case "inventor":
		return application{name, "ipt", filepath.Join(source, name, "plate.fcad"), 1}, nil
	case "solidworks":
		return application{name, "SLDPRT", filepath.Join(source, name, "plate.fcad"), 0}, nil
	case "freecad":
		return application{name, "FCStd", filepath.Join(source, "plate.fcad"), 1}, nil
	}
	return application{}, fmt.Errorf("unknown app %q", name)
}

type runner struct {
	application
	dir, cli, oracle, python, selection string
}

type nativeEvidence struct {
	Schema              int
	App, Version, Error string
	Native              bool `json:"native_app_run"`
	OK                  bool
	States              []struct {
		Name string
		MM   map[string]float64 `json:"reopened_mm"`
	}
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

func (r runner) evidence(out *report) error {
	var e nativeEvidence
	data, err := os.ReadFile(filepath.Join(r.dir, "native.json"))
	if err != nil {
		return err
	}
	if err = json.Unmarshal(data, &e); err != nil {
		return err
	}
	if e.Schema != 1 || e.App != r.name || !e.Native || e.Version == "" {
		return errors.New("missing or incompatible native app evidence")
	}
	out.Native = true
	out.Version = e.Version
	if !e.OK || e.Error != "" {
		return fmt.Errorf("native workflow failed: %s", e.Error)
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
func (r runner) fusion(pack string, timeout time.Duration) error {
	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	data, err := os.ReadFile(filepath.Join(pack, "plate.f3d"))
	if err != nil {
		return err
	}
	if err = os.Mkdir(r.dir, 0700); err != nil {
		return err
	}
	if err = os.WriteFile(filepath.Join(r.dir, "input.f3d"), data, 0600); err != nil {
		return err
	}
	request := filepath.Join(home, ".feruscad-plate-request")
	lock := request + ".lock"
	if err = os.Mkdir(lock, 0700); err != nil {
		return fmt.Errorf("Fusion request busy: %w", err)
	}
	defer os.Remove(lock)
	tmp := filepath.Join(lock, "request")
	if err = os.WriteFile(tmp, []byte(r.dir), 0600); err != nil {
		return err
	}
	defer os.Remove(tmp)
	if err = os.Rename(tmp, request); err != nil {
		return err
	}
	defer os.Remove(request)
	deadline := time.Now().Add(timeout)
	for time.Now().Before(deadline) {
		_, err = os.Stat(filepath.Join(r.dir, "native.json"))
		if err == nil {
			return nil
		}
		if !os.IsNotExist(err) {
			return err
		}
		time.Sleep(time.Second)
	}
	return errors.New("Fusion timed out, check the PlateValidation add-in and active dialogs")
}

func run(out *report) error {
	mode := flag.String("mode", "offline", "offline, native (requires native.json), or fusion (run add-in and verify)")
	app := flag.String("app", "fusion", "fusion, inventor, solidworks or freecad")
	pack := flag.String("pack", "", "existing test pack root")
	folder := flag.String("dir", "", "evidence directory, new for Fusion automation")
	cli := flag.String("cli", "feruscad", "FerusCAD executable")
	oracle := flag.String("oracle", "", "optional tools/fidelity/oracle.py")
	python := flag.String("python", "python3", "interpreter for the OCP oracle")
	selectID := flag.String("select", "", "FreeCAD final solid ID for documents with history")
	timeout := flag.Duration("timeout", 10*time.Minute, "Fusion response timeout")
	flag.Parse()
	out.App = *app
	if *folder == "" || *pack == "" || flag.NArg() != 0 {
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
		if err = r.fusion(*pack, *timeout); err != nil {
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
	err := run(&out)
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
