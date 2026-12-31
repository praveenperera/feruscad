package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
)

func command(dst any, refused bool, exe string, args ...string) error {
	data, err := exec.Command(exe, args...).Output()
	if refused && err == nil {
		return errors.New("source accepted the invalid radius")
	}
	if err != nil {
		var exit *exec.ExitError
		if !errors.As(err, &exit) {
			return err
		}
		if !refused || exit.ExitCode() != 1 {
			return fmt.Errorf("%s: %w: %.500s %.500s", exe, err, exit.Stderr, data)
		}
	}
	if err = json.Unmarshal(data, dst); err != nil {
		return fmt.Errorf("%s JSON: %w", exe, err)
	}
	return nil
}

func (r runner) checkRule(s state) (string, error) {
	check := func(radius float64) error {
		var v struct {
			OK       *bool
			Problems []struct{ Code, Message, Source string }
		}
		refused := radius > 3.5
		err := command(&v, refused, r.cli, "check", "--json", r.source,
			fmt.Sprintf("width=%gmm", s.Width), fmt.Sprintf("thickness=%gmm", s.Thickness), fmt.Sprintf("fillet=%gmm", radius))
		if err != nil {
			return err
		}
		if v.OK == nil || *v.OK == refused {
			return fmt.Errorf("unexpected source result for R%g", radius)
		}
		if !refused && len(v.Problems) > 0 {
			return fmt.Errorf("source reported problems for R%g", radius)
		}
		if refused {
			if len(v.Problems) != 1 || v.Problems[0].Code != "refused" || v.Problems[0].Message != "corner clearance" ||
				!strings.Contains(v.Problems[0].Source, "rounding <= 3.5mm") {
				return errors.New("expected only the 3.5 mm corner clearance refusal")
			}
		}
		return nil
	}
	if s.Fillet > 3.5 {
		if err := check(3.5); err != nil {
			return "", err
		}
		return "refused_as_expected", check(s.Fillet)
	}
	return "passed", check(s.Fillet)
}

type counts struct{ Known, Incomplete, Unknown *int }

func (c counts) one() bool {
	return c.Known != nil && *c.Known == 1 && c.Incomplete != nil && *c.Incomplete == 0 && c.Unknown != nil && *c.Unknown == 0
}

type inventory struct {
	Name, Format             string
	Definitions, Occurrences counts
	Items                    []struct {
		ID          string
		Missing     *string
		Occurrences []string
	}
}

func (r runner) convert(input, output, ext string) error {
	var inspection struct {
		OK bool
		inventory
	}
	if err := command(&inspection, false, r.cli, "inspect", "--json", input); err != nil {
		return err
	}
	if !inspection.OK || inspection.Name != filepath.Base(input) {
		return errors.New("failed or mismatched inspection")
	}
	if !strings.EqualFold(inspection.Format, ext) {
		return fmt.Errorf("unexpected format %s", inspection.Format)
	}
	args := []string{"convert", "--json", input, "--to", "step", "--out", output}
	subset := ext == "FCStd" && r.selection != ""
	if subset {
		// saved FreeCAD documents include hidden intermediate solids
		found := 0
		for _, item := range inspection.Items {
			if item.ID == r.selection && item.Missing == nil && len(item.Occurrences) == 1 {
				found++
			}
		}
		if found != 1 {
			return fmt.Errorf("no complete FreeCAD solid %s", r.selection)
		}
		args = append(args, "--select", r.selection)
	} else if !inspection.Definitions.one() || !inspection.Occurrences.one() || len(inspection.Items) != 1 ||
		inspection.Items[0].Missing != nil || len(inspection.Items[0].Occurrences) != 1 {
		return errors.New("expected one complete body and occurrence")
	}
	var conversion struct {
		OK        bool
		Status    string
		Source    inventory
		Artifact  struct{ Bytes int64 }
		Selection struct {
			Kind                     string
			IDs, Excluded            []string
			Definitions, Occurrences int
		}
		Checks struct {
			Readback string `json:"output_readback"`
		}
	}
	if err := command(&conversion, false, r.cli, args...); err != nil {
		return err
	}
	if !conversion.OK || conversion.Status != "written" || conversion.Checks.Readback != "passed" {
		return errors.New("STEP readback failed")
	}
	if !reflect.DeepEqual(inspection.inventory, conversion.Source) {
		return errors.New("conversion source differs from inspection")
	}
	sel := conversion.Selection
	if sel.Excluded == nil || sel.Definitions != 1 || sel.Occurrences != 1 ||
		(subset && (sel.Kind != "subset" || !slices.Equal(sel.IDs, []string{r.selection}))) ||
		(!subset && (sel.Kind != "whole" || len(sel.Excluded) != 0 || len(sel.IDs) != 0)) {
		return errors.New("incomplete or mismatched conversion selection")
	}
	info, err := os.Stat(output)
	if err != nil {
		return err
	}
	if info.Size() == 0 || info.Size() != conversion.Artifact.Bytes {
		return errors.New("STEP size differs from conversion report")
	}
	return nil
}

// A null coordinate otherwise decodes as zero, a valid lower bound.
type coordinates []float64

func (c *coordinates) UnmarshalJSON(data []byte) error {
	var values []*float64
	if err := json.Unmarshal(data, &values); err != nil {
		return err
	}
	*c = make(coordinates, len(values))
	for i, value := range values {
		if value == nil {
			return errors.New("null coordinate")
		}
		(*c)[i] = *value
	}
	return nil
}

type measurement struct {
	Low        []float64 `json:"low_mm"`
	High       []float64 `json:"high_mm"`
	MeshVolume float64   `json:"mesh_volume_mm3"`
	Geometry   plate     `json:"analytic"`
	OCPVolume  *float64  `json:"ocp_volume_mm3,omitempty"`
}

func (r runner) measure(s state, input, output, ext string) (measurement, error) {
	var m measurement
	if err := r.convert(input, output, ext); err != nil {
		return m, err
	}
	var v struct {
		OK    bool
		Parts []struct {
			File     string
			Size     []float64   `json:"size_mm"`
			Low      coordinates `json:"low_mm"`
			High     []float64   `json:"high_mm"`
			Volume   float64     `json:"volume_mm3"`
			Features []string
		}
	}
	if err := command(&v, false, r.cli, "measure", "--features", "--json", output); err != nil {
		return m, err
	}
	if !v.OK || len(v.Parts) != 1 {
		return m, errors.New("expected one measured part")
	}
	p := v.Parts[0]
	if p.File != output {
		return m, errors.New("measurement is for a different file")
	}
	m.Low, m.High, m.MeshVolume = p.Low, p.High, p.Volume
	bounds := []float64{r.offset, r.offset, 0, r.offset + s.Width, r.offset + 40, s.Thickness}
	if len(p.Low) != 3 || len(p.High) != 3 || !same(append(p.Low, p.High...), bounds) {
		return m, fmt.Errorf("wrong bounds %v to %v, want %v", p.Low, p.High, bounds)
	}
	span := []float64{p.High[0] - p.Low[0], p.High[1] - p.Low[1], p.High[2] - p.Low[2]}
	if !same(p.Size, []float64{s.Width, 40, s.Thickness}) || !same(p.Size, span) {
		return m, fmt.Errorf("inconsistent measured size %v", p.Size)
	}
	g, err := analytic(output, s, r.offset, p.Low, p.High)
	if err != nil {
		return m, err
	}
	m.Geometry = g
	through, blind := 0, 0
	wantThrough := fmt.Sprintf("hole, 6 mm, through, %g mm long", s.Thickness)
	for _, feature := range p.Features {
		description, _, _ := strings.Cut(feature, ", at ")
		switch description {
		case wantThrough:
			through++
		case "hole, 4 mm, blind, 4 mm deep, flat floor":
			blind++
		}
	}
	if through != 1 || blind != 1 {
		return m, fmt.Errorf("expected through and flat blind bores, got %v", p.Features)
	}
	// measure triangulates circular boundaries, use it only as a gross volume check
	if math.Abs(p.Volume-g.Volume) > 2 {
		return m, fmt.Errorf("mesh volume %g inconsistent with plate %g", p.Volume, g.Volume)
	}
	if r.oracle != "" {
		path := output
		if ext == "step" {
			path = input
		}
		var o struct {
			Valid                 bool
			Solids, Shells, Faces int
			Open                  *int `json:"open_shells"`
			Loose                 *int `json:"loose_faces"`
			Volume                float64
			Bounds                []coordinates
		}
		if err := command(&o, false, r.python, r.oracle, path, "plate"); err != nil {
			return m, err
		}
		// Normalization can merge split cylindrical faces in vendor exports.
		if path == output && o.Faces != g.Faces {
			return m, fmt.Errorf("OCP reports %d faces, STEP has %d", o.Faces, g.Faces)
		}
		if !o.Valid || o.Solids != 1 || o.Shells != 1 || o.Open == nil || *o.Open != 0 || o.Loose == nil || *o.Loose != 0 {
			return m, errors.New("OCP expected one valid solid with one closed shell and no loose faces")
		}
		if len(o.Bounds) != 1 || !same(o.Bounds[0], bounds) {
			return m, fmt.Errorf("OCP bounds %v, want %v", o.Bounds, bounds)
		}
		if math.Abs(o.Volume-g.Volume) > 1e-4 {
			return m, fmt.Errorf("OCP volume %g inconsistent with plate %g", o.Volume, g.Volume)
		}
		m.OCPVolume = &o.Volume
	}
	return m, nil
}
