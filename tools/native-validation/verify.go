package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os/exec"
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

func (r runner) convert(input, output, ext string) error {
	var inventory struct {
		Format                   string
		Definitions, Occurrences counts
		Items                    []struct {
			ID          string
			Missing     *string
			Occurrences []string
		}
	}
	if err := command(&inventory, false, r.cli, "inspect", "--json", input); err != nil {
		return err
	}
	if !strings.EqualFold(inventory.Format, ext) {
		return fmt.Errorf("unexpected format %s", inventory.Format)
	}
	args := []string{"convert", "--json", input, "--to", "step", "--out", output}
	if ext == "FCStd" && r.selection != "" {
		// saved FreeCAD documents include hidden intermediate solids
		found := false
		for _, item := range inventory.Items {
			if item.ID == r.selection && item.Missing == nil && len(item.Occurrences) == 1 {
				found = true
			}
		}
		if !found {
			return fmt.Errorf("no complete FreeCAD solid %s", r.selection)
		}
		args = append(args, "--select", r.selection)
	} else if !inventory.Definitions.one() || !inventory.Occurrences.one() {
		return errors.New("expected one complete body and occurrence")
	}
	var conversion struct {
		Status string
		Checks struct {
			Readback string `json:"output_readback"`
		}
	}
	if err := command(&conversion, false, r.cli, args...); err != nil {
		return err
	}
	if conversion.Status != "written" || conversion.Checks.Readback != "passed" {
		return errors.New("STEP readback failed")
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
			Low      []float64 `json:"low_mm"`
			High     []float64 `json:"high_mm"`
			Volume   float64   `json:"volume_mm3"`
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
	m.Low, m.High, m.MeshVolume = p.Low, p.High, p.Volume
	bounds := []float64{r.offset, r.offset, 0, r.offset + s.Width, r.offset + 40, s.Thickness}
	if len(p.Low) != 3 || len(p.High) != 3 || !same(append(p.Low, p.High...), bounds) {
		return m, fmt.Errorf("wrong bounds %v to %v, want %v", p.Low, p.High, bounds)
	}
	g, err := analytic(output, s, r.offset, p.Low, p.High)
	if err != nil {
		return m, err
	}
	m.Geometry = g
	features := strings.Join(p.Features, "\n")
	if !strings.Contains(features, "through,") || !strings.Contains(features, "blind,") || !strings.Contains(features, "flat floor") {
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
			Valid          bool
			Solids, Shells int
			Open           *int `json:"open_shells"`
			Loose          *int `json:"loose_faces"`
			Volume         float64
			Bounds         [][]float64
		}
		if err := command(&o, false, r.python, r.oracle, path, "plate"); err != nil {
			return m, err
		}
		if !o.Valid || o.Solids != 1 || o.Shells != 1 || o.Open == nil || *o.Open != 0 || o.Loose == nil || *o.Loose != 0 ||
			len(o.Bounds) != 1 || !same(o.Bounds[0], bounds) || math.Abs(o.Volume-g.Volume) > 1e-4 {
			return m, fmt.Errorf("OCP rejected solid, volume or bounds: %+v", o)
		}
		m.OCPVolume = &o.Volume
	}
	return m, nil
}
