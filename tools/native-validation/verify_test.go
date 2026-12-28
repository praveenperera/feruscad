package main

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func write(t *testing.T, path string, data []byte) {
	t.Helper()
	if err := os.WriteFile(path, data, 0600); err != nil {
		t.Fatal(err)
	}
}

func read(t *testing.T, path string) []byte {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func TestOfflineEvidence(t *testing.T) {
	r := runner{application: application{name: "fusion"}, dir: t.TempDir()}
	for _, data := range []string{
		`{"schema":2,"app":"fusion","version":"mock","native_app_run":false,"ok":true}`,
		`{"schema":2,"app":"fusion","version":"mock","ok":true}`,
	} {
		write(t, filepath.Join(r.dir, "native.json"), []byte(data))
		var out report
		if err := r.verify(&out, true); err == nil || out.Native || !strings.Contains(err.Error(), "evidence") {
			t.Fatalf("promoted offline evidence: %+v %v", out, err)
		}
	}
}

func (r runner) export(t *testing.T, s state, source, stem string) {
	t.Helper()
	base := filepath.Join(r.dir, stem)
	args := []string{"export", "--json", source, fmt.Sprintf("width=%gmm", s.Width), fmt.Sprintf("thickness=%gmm", s.Thickness), fmt.Sprintf("fillet=%gmm", s.Fillet), "--step", base + ".step", "--out", base + "-out"}
	if r.name != "freecad" {
		args = append(args, "--cad-history", "strict", "--"+strings.ToLower(r.ext), base+"."+r.ext)
	}
	var v struct{ OK bool }
	if err := command(&v, false, r.cli, args...); err != nil || !v.OK {
		t.Fatalf("export %s: %v", stem, err)
	}
	if r.name == "freecad" {
		// these offline fixtures have a saved solid without a FreeCAD recompute
		var result struct{ Status string }
		if err := command(&result, false, r.cli, "convert", "--json", base+".step", "--to", "fcstd", "--out", base+".FCStd"); err != nil || result.Status != "written" {
			t.Fatalf("FCStd fixture: %v", err)
		}
	}
}

func (r runner) offline(t *testing.T, label string) report {
	t.Helper()
	out := report{Schema: 1, App: r.name}
	err := r.verify(&out, false)
	out.OK = err == nil
	if err != nil {
		out.Error = err.Error()
	}
	data, err := json.MarshalIndent(out, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	write(t, filepath.Join(r.dir, label+".json"), data)
	if out.Native {
		t.Fatal("offline result marked native")
	}
	return out
}

func TestRoundTrips(t *testing.T) {
	packs := os.Getenv("PLATE_PACKS")
	if packs == "" {
		t.Skip("set PLATE_PACKS to the parent directory of both native packs")
	}
	cli := os.Getenv("FERUSCAD")
	if cli == "" {
		cli = "feruscad"
	}
	root := os.Getenv("PLATE_RESULTS")
	if root == "" {
		root = t.TempDir()
	}
	for _, name := range []string{"fusion", "inventor", "solidworks", "freecad"} {
		t.Run(name, func(t *testing.T) {
			pack := "fusion-mac"
			if name == "inventor" || name == "solidworks" {
				pack = "thavish-inventor-solidworks"
			}
			app, err := appFor(name, filepath.Join(packs, pack))
			if err != nil {
				t.Fatal(err)
			}
			dir, err := os.MkdirTemp(root, name+"-")
			if err != nil {
				t.Fatal(err)
			}
			t.Log(dir)
			r := runner{application: app, dir: dir, cli: cli}
			source := string(read(t, r.source))
			// synthesize only the disallowed shape, check the untouched source in verify
			trial := filepath.Join(dir, "trial.fcad")
			write(t, trial, []byte(strings.Replace(source, `require rounding <= 3.5mm, "corner clearance"`, "", 1)))
			for _, s := range plan() {
				src := r.source
				if s.Name == "limit" {
					src = trial
				}
				r.export(t, s, src, s.Name)
			}
			out := r.offline(t, "verified")
			if !out.OK || len(out.States) != 6 {
				t.Fatal(out.Error)
			}
			for i, want := range []float64{23647.677013, 28447.677013, 23647.677013, 28387.265513, 28369.238958, 28387.265513} {
				for _, m := range []measurement{out.States[i].Saved, out.States[i].STEP} {
					if math.Abs(m.Geometry.Volume-want) > 1e-5 {
						t.Fatalf("%s volume %.9f", out.States[i].Name, m.Geometry.Volume)
					}
				}
			}
			if out.States[4].Rule != "refused_as_expected" || out.States[5].Rule != "passed" {
				t.Fatal("wrong limit results")
			}
			if name != "fusion" {
				return
			}
			testRunner, manifest := sampleEvidence(t, r.dir)
			testRunner.cli = r.cli
			if err := os.Mkdir(filepath.Dir(testRunner.source), 0700); err != nil {
				t.Fatal(err)
			}
			write(t, testRunner.source, []byte(source))
			var verified report
			if err := run(&verified, nativeArgs(t, testRunner, manifest)); err != nil || !verified.Native || len(verified.States) != 6 || verified.States[1].Saved.Geometry.BoreX != 36 {
				t.Fatalf("native verification: %v", err)
			}
			for _, bad := range []struct {
				label, from, to, ext, reason string
				index                        int
			}{
				{"stale-bore", "radius: 3mm, at: (half + 1mm", "radius: 3mm, at: (31mm", "f3d", "bore", 1},
				{"deep-blind", "extrude(4mm)", "extrude(5mm)", "step", "blind", 3},
			} {
				s := plan()[bad.index]
				broken := filepath.Join(dir, bad.label+".fcad")
				write(t, broken, []byte(strings.Replace(source, bad.from, bad.to, 1)))
				r.export(t, s, broken, bad.label)
				target := filepath.Join(dir, s.Name+"."+bad.ext)
				original := read(t, target)
				write(t, target, read(t, filepath.Join(dir, bad.label+"."+bad.ext)))
				failure := r.offline(t, bad.label)
				write(t, target, original)
				if failure.OK || !strings.Contains(failure.Error, s.Name+"."+bad.ext) || !strings.Contains(failure.Error, bad.reason) {
					t.Fatalf("%s: %s", bad.label, failure.Error)
				}
				t.Log(failure.Error)
			}
		})
	}
}
