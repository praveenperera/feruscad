package main

import (
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestEvidenceIntegrity(t *testing.T) {
	for _, tc := range []struct{ name, want string }{
		{"clean", ""},
		{"same restored geometry", ""},
		{"blank version", "missing or incompatible native app evidence"},
		{"missing baseline", "incomplete native workflow"},
		{"missing width", "incomplete native workflow"},
		{"missing final", "incomplete native workflow"},
		{"skipped restore", "expected reopen of restored, got thickness"},
		{"skipped limit", "expected reopen of limit, got accepted"},
		{"unchanged width", "width reopened width: got 60, want 72 mm"},
		{"extra dimension", "width unexpected reopened parameters"},
		{"missing dependent value", "width missing reopened half"},
		{"wrong final radius", "accepted reopened rounding: got 4, want 3 mm"},
		{"unfinished", `unfinished native stage "reopen"`},
		{"different pack", "input SHA-256 differs from original pack"},
		{"mixed part", "width.f3d: missing or mismatched SHA-256"},
		{"mixed STEP", "accepted.step: missing or mismatched SHA-256"},
		{"partial hashes", "limit.f3d: missing or mismatched SHA-256"},
		{"extra revision", "unexpected files in SHA-256 manifest"},
		{"empty export", "accepted.step is empty"},
		{"baseline copied", "width.f3d reuses incompatible nominal.f3d"},
		{"changed thickness", "thickness.step reuses incompatible restored.step"},
		{"changed fillet", "limit.step reuses incompatible thickness.step"},
		{"earlier export", "accepted.step reuses incompatible width.step"},
		{"part as STEP", "width.step reuses incompatible width.f3d"},
		{"duplicate status", `duplicate native field "OK"`},
		{"duplicate states", `duplicate native field "States"`},
		{"duplicate hash", `duplicate native field "width.step"`},
		{"unverified revision", `json: unknown field "git_sha"`},
		{"unverified pack", `json: unknown field "pack_id"`},
		{"unverified summary", `json: unknown field "geometry"`},
		{"trailing report", "trailing native evidence"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			r, e := sampleEvidence(t, "")
			path := func(name string) string { return filepath.Join(r.dir, name) }
			replace := func(name, from string) {
				var data []byte
				if from != "" {
					data = read(t, path(from))
				}
				write(t, path(name), data)
				e.Hashes[name] = fmt.Sprintf("%x", sha256.Sum256(data))
			}
			switch tc.name {
			case "clean":
				e.Stage = "complete"
				e.ProgressWritesSkipped = 1
			case "same restored geometry":
				replace("restored.step", "nominal.step")
				replace("accepted.step", "thickness.step")
			case "blank version":
				e.Version = " \t"
			case "missing baseline":
				e.States = e.States[1:]
			case "missing width":
				e.States = append(e.States[:1], e.States[2:]...)
			case "missing final":
				e.States = e.States[:5]
			case "skipped restore":
				e.States[2] = e.States[3]
			case "skipped limit":
				e.States[4] = e.States[5]
			case "unchanged width":
				e.States[1].MM = e.States[0].MM
			case "extra dimension":
				e.States[1].MM["length"] = 60
			case "missing dependent value":
				delete(e.States[1].MM, "half")
			case "wrong final radius":
				e.States[5].MM["rounding"] = 4
			case "unfinished":
				e.Stage = "reopen"
			case "different pack":
				write(t, r.input, []byte("new pack"))
			case "mixed part":
				write(t, path("width.f3d"), []byte("another revision"))
			case "mixed STEP":
				write(t, path("accepted.step"), read(t, path("limit.step")))
			case "partial hashes":
				delete(e.Hashes, "limit.f3d")
			case "extra revision":
				e.Hashes["old.step"] = e.Hashes["limit.step"]
			case "empty export":
				replace("accepted.step", "")
			case "baseline copied":
				replace("width.f3d", "nominal.f3d")
			case "changed thickness":
				replace("thickness.step", "restored.step")
			case "changed fillet":
				replace("limit.step", "thickness.step")
			case "earlier export":
				replace("accepted.step", "width.step")
			case "part as STEP":
				replace("width.step", "width.f3d")
			}
			nativeArgs(t, r, e)
			manifest := path("native.json")
			data := string(read(t, manifest))
			switch tc.name {
			case "duplicate status":
				data = `{"ok":false,` + data[1:]
			case "duplicate states":
				data = `{"ſtates":[],` + data[1:]
			case "duplicate hash":
				data = strings.Replace(data, `"width.step":`, `"width.step":"old","width.step":`, 1)
			case "unverified revision":
				data = strings.Replace(data, `"name":"width"`, `"name":"width","git_sha":"other"`, 1)
			case "unverified pack":
				data = `{"pack_id":"other",` + data[1:]
			case "unverified summary":
				data = strings.Replace(data, `"name":"width"`, `"name":"width","geometry":{"width":60}`, 1)
			case "trailing report":
				data += "{}"
			}
			write(t, manifest, []byte(data))
			var out report
			err := r.evidence(&out)
			if tc.want == "" {
				if err != nil || !out.Native || out.Version != "test" {
					t.Fatalf("clean report: %+v, %v", out, err)
				}
			} else if err == nil || err.Error() != tc.want || out.Native || out.Version != "" {
				t.Fatalf("want %q, got %v, %+v", tc.want, err, out)
			}
		})
	}
}

// The test executable stands in for both CLI processes, including their exit codes.
func TestMain(m *testing.M) {
	if fault := os.Getenv("PLATE_TEST_CLI"); fault != "" {
		fixtureCLI(os.Args[1:], fault)
		return
	}
	os.Exit(m.Run())
}

func fixtureCLI(args []string, fault string) {
	if args[0] == "check" {
		if fault == "contradictory check" {
			fmt.Print(`{"ok":true,"problems":[{"code":"refused"}]}`)
			return
		}
		if args[len(args)-1] == "fillet=4mm" && fault != "accepted limit" {
			fmt.Print(`{"ok":false,"problems":[{"code":"refused","message":"corner clearance","source":"rounding <= 3.5mm"}]}`)
			os.Exit(1)
		}
		fmt.Print(`{"ok":true}`)
		return
	}
	path := args[2]
	if args[0] == "measure" {
		path = args[3]
	}
	if args[0] == "oracle" {
		path = args[1]
		if strings.HasSuffix(path, ".step.step") {
			panic("oracle must read the original vendor export")
		}
	}
	name := filepath.Base(path)
	if args[0] == "measure" || args[0] == "oracle" && strings.HasSuffix(name, ".f3d.step") {
		name = strings.TrimSuffix(name, ".step")
	}
	data, err := os.ReadFile(path)
	if err != nil {
		panic(err)
	}
	stem, _, _ := strings.Cut(strings.TrimPrefix(string(data), "/*"), ".")
	_, ext, _ := strings.Cut(name, ".")
	index := map[string]int{"nominal": 0, "width": 1, "restored": 2, "thickness": 3, "limit": 4, "accepted": 5}[stem]
	s := plan()[index]
	volume := []float64{23647.677013, 28447.677013, 23647.677013, 28387.265513, 28369.238958, 28387.265513}[index]
	target := "nominal.step"
	switch fault {
	case "stale bore":
		target = "width.f3d"
	case "wrong face count":
		target = "nominal.f3d"
	case "wrong subset kind", "wrong subset ID", "duplicate body":
		target = "nominal.FCStd"
	}
	if name != target {
		fault = ""
	}
	type object = map[string]any
	counts := object{"known": 1, "unknown": 0, "incomplete": 0}
	item := object{"id": "body-1", "occurrences": []string{"body-1.1"}}
	inv := object{"name": name, "format": ext, "definitions": counts, "occurrences": counts, "items": []object{item}}
	// Keep the conversion source identical so only the inspection check can fail.
	switch fault {
	case "partial inventory":
		inv["definitions"] = object{"known": 1, "unknown": 1, "incomplete": 0}
	case "missing denominator":
		inv["occurrences"] = object{"known": 1, "unknown": 0}
	case "wrong inspection name":
		inv["name"] = "other.step"
	case "extra item", "duplicate body":
		inv["items"] = []object{item, item}
	case "missing item":
		item["missing"] = "geometry"
	case "no item occurrences":
		item["occurrences"] = []string{}
	}
	high := []float64{1 + s.Width, 41, s.Thickness}
	var result object
	switch args[0] {
	case "inspect":
		inv["ok"] = fault != "failed inspection"
		result = inv
	case "convert":
		step := "/*" + stem + ".*/\n" + fixtureSTEP(s, fault)
		if err := os.WriteFile(args[6], []byte(step), 0600); err != nil {
			panic(err)
		}
		bytes := len(step)
		sel := object{"kind": "whole", "definitions": 1, "occurrences": 1, "excluded": []string{}}
		if len(args) == 9 && args[7] == "--select" {
			sel["kind"] = "subset"
			sel["ids"] = []string{args[8]}
		}
		switch fault {
		case "wrong subset kind":
			sel["kind"] = "whole"
		case "wrong subset ID":
			sel["ids"] = []string{"body-2"}
		case "wrong whole kind":
			sel["kind"] = "subset"
		case "unexpected whole IDs":
			sel["ids"] = []string{"body-1"}
		case "two definitions":
			sel["definitions"] = 2
		case "mixed inspection":
			inv["name"] = "width.step"
		case "excluded body":
			sel["excluded"] = []string{"body-2"}
		case "missing exclusions":
			delete(sel, "excluded")
		case "zero occurrences":
			sel["occurrences"] = 0
		case "truncated":
			bytes++
		}
		result = object{"ok": fault != "failed conversion", "status": "written", "source": inv, "artifact": object{"bytes": bytes}, "selection": sel, "checks": object{"output_readback": "passed"}}
	case "measure":
		size := []float64{s.Width, 40, s.Thickness}
		switch fault {
		case "wrong file":
			path = "other.step"
		case "wrong size":
			size[0] = 72
		case "wrong bounds":
			high[2] = 12
		case "wrong volume":
			volume = 24000
		}
		part := object{"file": path, "low_mm": []int{1, 1, 0}, "high_mm": high, "size_mm": size, "volume_mm3": volume,
			"features": []string{fmt.Sprintf("hole, 6 mm, through, %g mm long", s.Thickness), "hole, 4 mm, blind, 4 mm deep, flat floor"}}
		if fault == "null origin" {
			part["low_mm"] = []any{1, 1, nil}
		}
		if fault == "wrong blind depth" {
			part["features"] = []string{"hole, 6 mm, through, 10 mm long", "hole, 4 mm, blind, 5 mm deep, flat floor"}
		}
		if fault == "missing through bore" {
			part["features"] = []string{"hole, 4 mm, blind, 4 mm deep, flat floor"}
		}
		result = object{"ok": true, "parts": []object{part}}
	case "oracle":
		result = object{"valid": true, "solids": 1, "shells": 1, "faces": 10, "open_shells": 0, "loose_faces": 0, "volume": volume}
		switch fault {
		case "split cylinders":
			result["faces"] = 12
		case "wrong face count":
			result["faces"] = 9
		case "invalid solid":
			result["valid"] = false
		case "two solids":
			result["solids"] = 2
		case "two shells":
			result["shells"] = 2
		case "open shell":
			result["open_shells"] = 1
		case "missing open count":
			delete(result, "open_shells")
		case "loose face":
			result["loose_faces"] = 1
		case "missing loose count":
			delete(result, "loose_faces")
		case "oracle bounds":
			high[0] = 73
		case "oracle volume":
			result["volume"] = 23647
		}
		result["bounds"] = [][]float64{append([]float64{1, 1, 0}, high...)}
	default:
		panic(args)
	}
	if err := json.NewEncoder(os.Stdout).Encode(result); err != nil {
		panic(err)
	}
}

// Only normalized records consumed by analytic are needed here.
func fixtureSTEP(s state, fault string) string {
	var b strings.Builder
	id := 0
	add := func(format string, args ...any) int {
		id++
		fmt.Fprintf(&b, "#%d=%s;\n", id, fmt.Sprintf(format, args...))
		return id
	}
	x := add("DIRECTION('',(1,0,0))")
	y := add("DIRECTION('',(0,1,0))")
	z := add("DIRECTION('',(0,0,1))")
	axis := func(a, b, c float64, dir int) int {
		point := add("CARTESIAN_POINT('',(%g,%g,%g))", a, b, c)
		return add("AXIS2_PLACEMENT_3D('',#%d,#%d,#1)", point, dir)
	}
	var faces []string
	face := func(surface int) {
		n := add("ADVANCED_FACE('',(#1),#%d,.T.)", surface)
		faces = append(faces, fmt.Sprintf("#%d", n))
	}
	for _, p := range []int{axis(1, 1, 0, x), axis(1+s.Width, 1, 0, x), axis(1, 1, 0, y), axis(1, 41, 0, y), axis(1, 1, 0, z), axis(1, 1, 4, z), axis(1, 1, s.Thickness, z)} {
		face(add("PLANE('',#%d)", p))
	}
	wall := func(a, b, r, h float64) {
		base := axis(a, b, 0, z)
		if fault == "unused surface" && r == 2 {
			add("CYLINDRICAL_SURFACE('',#%d,%g)", base, r)
		}
		face(add("CYLINDRICAL_SURFACE('',#%d,%g)", base, r))
		add("CIRCLE('',#%d,%g)", base, r)
		add("CIRCLE('',#%d,%g)", axis(a, b, h, z), r)
	}
	bore := s.Width / 2
	if fault == "stale bore" {
		bore = 30
	}
	wall(1+bore, 21, 3, s.Thickness)
	wall(13, 21, 2, 4)
	wall(1+s.Width-s.Fillet, 41-s.Fillet, s.Fillet, s.Thickness)
	switch fault {
	case "partial shell":
		faces = faces[:9]
	case "repeated face":
		faces[9] = faces[0]
	case "malformed shell":
		b.WriteString("#100=CLOSED_SHELL('',(#19);\n")
		return b.String()
	}
	add("CLOSED_SHELL('',(%s))", strings.Join(faces, ","))
	switch fault {
	case "duplicate face ID":
		return strings.Replace(b.String(), faces[1]+"=ADVANCED_FACE", faces[0]+"=ADVANCED_FACE", 1)
	case "second shell":
		b.WriteString("#100=CLOSED_SHELL('',(#19));\n")
	}
	return b.String()
}

func TestFreeCADSelection(t *testing.T) {
	for _, tc := range []struct{ fault, want string }{
		{"clean", ""},
		{"duplicate body", "nominal.FCStd: no complete FreeCAD solid body-1"},
		{"wrong subset kind", "nominal.FCStd: incomplete or mismatched conversion selection"},
		{"wrong subset ID", "nominal.FCStd: incomplete or mismatched conversion selection"},
	} {
		t.Run(tc.fault, func(t *testing.T) {
			t.Setenv("PLATE_TEST_CLI", tc.fault)
			dir := t.TempDir()
			for _, s := range plan() {
				for _, ext := range []string{".FCStd", ".step"} {
					name := s.Name + ext
					write(t, filepath.Join(dir, name), []byte(name))
				}
			}
			var out report
			err := run(&out, []string{"-mode", "offline", "-app", "freecad", "-select", "body-1",
				"-pack", dir, "-dir", dir, "-cli", os.Args[0]})
			if (err == nil) != (tc.want == "") || err != nil && err.Error() != tc.want {
				t.Fatalf("want %q, got %v", tc.want, err)
			}
		})
	}
}

func TestReturnedArtifacts(t *testing.T) {
	const invalidOracle = "nominal.step: OCP expected one valid solid with one closed shell and no loose faces"
	const invalidInventory = "nominal.step: expected one complete body and occurrence"
	const invalidSelection = "nominal.step: incomplete or mismatched conversion selection"
	for _, tc := range []struct {
		fault, want string
		completed   int
	}{
		{"clean", "", 6},
		{"offline", "", 6},
		{"failed inspection", "nominal.step: failed or mismatched inspection", 0},
		{"wrong inspection name", "nominal.step: failed or mismatched inspection", 0},
		{"partial inventory", invalidInventory, 0},
		{"missing denominator", invalidInventory, 0},
		{"extra item", invalidInventory, 0},
		{"missing item", invalidInventory, 0},
		{"no item occurrences", invalidInventory, 0},
		{"failed conversion", "nominal.step: STEP readback failed", 0},
		{"mixed inspection", "nominal.step: conversion source differs from inspection", 0},
		{"excluded body", invalidSelection, 0},
		{"missing exclusions", invalidSelection, 0},
		{"zero occurrences", invalidSelection, 0},
		{"two definitions", invalidSelection, 0},
		{"wrong whole kind", invalidSelection, 0},
		{"unexpected whole IDs", invalidSelection, 0},
		{"truncated", "nominal.step: STEP size differs from conversion report", 0},
		{"wrong file", "nominal.step: measurement is for a different file", 0},
		{"wrong size", "nominal.step: inconsistent measured size [72 40 10]", 0},
		{"wrong bounds", "nominal.step: wrong bounds [1 1 0] to [61 41 12], want [1 1 0 61 41 10]", 0},
		{"wrong volume", "nominal.step: mesh volume 24000 inconsistent with plate 23647.67701342525", 0},
		{"wrong blind depth", "nominal.step: expected through and flat blind bores, got [hole, 6 mm, through, 10 mm long hole, 4 mm, blind, 5 mm deep, flat floor]", 0},
		{"missing through bore", "nominal.step: expected through and flat blind bores, got [hole, 4 mm, blind, 4 mm deep, flat floor]", 0},
		{"unused surface", "nominal.step: 1 unused plate surfaces", 0},
		{"second shell", "nominal.step: unexpected plate shell: #100=CLOSED_SHELL('',(#19));", 0},
		{"malformed shell", "nominal.step: unexpected plate shell: #100=CLOSED_SHELL('',(#19);", 0},
		{"duplicate face ID", "nominal.step: duplicate plate face #19", 0},
		{"partial shell", "nominal.step: shell lists 9 of 10 plate faces", 0},
		{"repeated face", "nominal.step: unknown or repeated shell face #19", 0},
		{"null origin", "nominal.step: " + os.Args[0] + " JSON: null coordinate", 0},
		{"oracle bounds", "nominal.step: OCP bounds [[1 1 0 73 41 10]], want [1 1 0 61 41 10]", 0},
		{"oracle volume", "nominal.step: OCP volume 23647 inconsistent with plate 23647.67701342525", 0},
		{"split cylinders", "", 6},
		{"wrong face count", "nominal.f3d: OCP reports 9 faces, STEP has 10", 0},
		{"invalid solid", invalidOracle, 0},
		{"two solids", invalidOracle, 0},
		{"two shells", invalidOracle, 0},
		{"open shell", invalidOracle, 0},
		{"missing open count", invalidOracle, 0},
		{"loose face", invalidOracle, 0},
		{"missing loose count", invalidOracle, 0},
		{"unchanged geometry", "width.step: wrong bounds [1 1 0] to [61 41 10], want [1 1 0 73 41 10]", 1},
		{"stale bore", "width.f3d: unexpected bore or fillet R3 at (30,20), expected bore X 36", 1},
		{"contradictory check", "nominal source: source reported problems for R3", 0},
		{"accepted limit", "limit source: source accepted the invalid radius", 4},
		{"old radius", "accepted.step: unexpected bore or fillet R4 at (56,36), expected bore X 30", 5},
	} {
		t.Run(tc.fault, func(t *testing.T) {
			t.Setenv("PLATE_TEST_CLI", tc.fault)
			r, e := sampleEvidence(t, "")
			switch tc.fault {
			case "unchanged geometry", "old radius":
				name, prior := "width.step", "nominal.step"
				if tc.fault == "old radius" {
					name, prior = "accepted.step", "limit.step"
				}
				data := append(read(t, filepath.Join(r.dir, prior)), '\n')
				write(t, filepath.Join(r.dir, name), data)
				e.Hashes[name] = fmt.Sprintf("%x", sha256.Sum256(data))
			}
			r.cli = os.Args[0]
			args := append(nativeArgs(t, r, e), "-oracle", "oracle", "-python", r.cli)
			native := tc.fault != "offline"
			if !native {
				args[1] = "offline"
			}
			var out report
			err := run(&out, args)
			if (err == nil) != (tc.want == "") || err != nil && err.Error() != tc.want {
				t.Fatalf("want %q, got %v", tc.want, err)
			}
			if out.Native != native || len(out.States) != tc.completed {
				t.Fatalf("native=%v, completed %d states, want %d", out.Native, len(out.States), tc.completed)
			}
			if tc.fault == "split cylinders" && (out.States[0].STEP.Geometry.Faces != 10 || out.States[0].STEP.OCPVolume == nil) {
				t.Fatalf("expected ten normalized faces and vendor oracle evidence: %+v", out.States[0].STEP)
			}
			if err == nil && (out.States[1].Saved.Geometry.BoreX != 36 || out.States[4].Rule != "refused_as_expected" || out.States[5].STEP.Geometry.Radius != 3) {
				t.Fatalf("unexpected measurements: %+v", out.States)
			}
		})
	}
}
