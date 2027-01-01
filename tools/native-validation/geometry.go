package main

import (
	"bufio"
	"fmt"
	"math"
	"os"
	"regexp"
	"strconv"
	"strings"
)

type plate struct {
	Faces   int     `json:"faces"`
	BoreX   float64 `json:"bore_x_from_edge_mm"`
	Through float64 `json:"through_length_mm"`
	Blind   float64 `json:"blind_depth_mm"`
	Radius  float64 `json:"fillet_mm"`
	Volume  float64 `json:"volume_mm3"`
}

func near(a, b float64) bool { return math.Abs(a-b) <= 1e-6 }

func same(a, b []float64) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if !near(a[i], b[i]) {
			return false
		}
	}
	return true
}

type axis struct{ point, direction [3]float64 }

type cylinder struct {
	name                 string
	x, y, radius, height float64
	wall, bottom, top    bool
}

// Read only FerusCAD's normalized, millimetre STEP records, never vendor text
var record = regexp.MustCompile(`^(#[0-9]+)=(CARTESIAN_POINT|DIRECTION|AXIS2_PLACEMENT_3D|CIRCLE|CYLINDRICAL_SURFACE|PLANE)\('',(.*)\);$`)

func analytic(path string, s state, offset float64, low, high []float64) (plate, error) {
	var g plate
	f, err := os.Open(path)
	if err != nil {
		return g, err
	}
	defer f.Close()
	walls := []cylinder{
		{name: "through bore", x: s.Width / 2, y: 20, radius: 3, height: s.Thickness},
		{name: "blind bore", x: 12, y: 20, radius: 2, height: 4},
		{name: "fillet", x: s.Width - s.Fillet, y: 40 - s.Fillet, radius: s.Fillet, height: s.Thickness},
	}
	points := map[string][3]float64{}
	axes := map[string]axis{}
	planes := [3][]float64{{offset, offset + s.Width}, {offset, offset + 40}, {0, 4, s.Thickness}}
	scanner := bufio.NewScanner(f)
	surfaces := make(map[string]bool)
	faces := make(map[string]bool)
	var shell []string
	for scanner.Scan() {
		line := scanner.Text()
		if _, list, ok := strings.Cut(line, "=CLOSED_SHELL('',("); ok {
			if shell != nil || !strings.HasSuffix(list, "));") {
				return g, fmt.Errorf("unexpected plate shell: %s", line)
			}
			shell = strings.Split(strings.TrimSuffix(list, "));"), ",")
			continue
		}
		if face, _, ok := strings.Cut(line, "=ADVANCED_FACE("); ok {
			// every face must use one of the checked planes or cylinders
			_, tail, ok := strings.Cut(line, "),")
			id, _, _ := strings.Cut(tail, ",")
			if !ok || !surfaces[id] {
				return g, fmt.Errorf("unrecognized plate face: %s", line)
			}
			if faces[face] {
				return g, fmt.Errorf("duplicate plate face %s", face)
			}
			faces[face] = true
			delete(surfaces, id)
			continue
		}
		match := record.FindStringSubmatch(line)
		if match == nil {
			continue
		}
		id, kind := match[1], match[2]
		args := strings.Split(strings.Trim(match[3], "()"), ",")
		switch kind {
		case "CARTESIAN_POINT", "DIRECTION":
			var p [3]float64
			if len(args) != 3 {
				return g, fmt.Errorf("bad vector %s", id)
			}
			for i, v := range args {
				p[i], err = strconv.ParseFloat(v, 64)
				if err != nil {
					return g, err
				}
			}
			points[id] = p
		case "AXIS2_PLACEMENT_3D":
			if len(args) != 3 {
				return g, fmt.Errorf("bad placement %s", id)
			}
			p, ok := points[args[0]]
			if !ok {
				return g, fmt.Errorf("unknown point %s", id)
			}
			axes[id] = axis{p, points[args[1]]}
		case "PLANE":
			a := axes[args[0]]
			found := false
			for i, values := range planes {
				if !near(math.Abs(a.direction[i]), 1) {
					continue
				}
				for j, v := range values {
					if near(a.point[i], v) {
						planes[i] = append(values[:j], values[j+1:]...)
						found = true
						break
					}
				}
			}
			if !found {
				return g, fmt.Errorf("unexpected plane at %v, check blind depth and stock", a.point)
			}
			surfaces[id] = true
		case "CYLINDRICAL_SURFACE", "CIRCLE":
			a := axes[args[0]]
			if len(args) != 2 || !near(math.Abs(a.direction[2]), 1) {
				return g, fmt.Errorf("bad vertical axis %s", id)
			}
			radius, err := strconv.ParseFloat(args[1], 64)
			if err != nil {
				return g, err
			}
			x, y, z := a.point[0]-offset, a.point[1]-offset, a.point[2]
			found := false
			for i := range walls {
				w := &walls[i]
				if !near(w.x, x) || !near(w.y, y) || !near(w.radius, radius) {
					continue
				}
				found = true
				if kind == "CYLINDRICAL_SURFACE" {
					surfaces[id] = true
					w.wall = true
					w.x, w.radius = x, radius
				} else if near(z, 0) {
					w.bottom = true
				} else if near(z, w.height) {
					w.top = true
					w.height = z
				} else {
					return g, fmt.Errorf("%s ends at %g mm, expected 0 or %g", w.name, z, w.height)
				}
				break
			}
			if !found {
				return g, fmt.Errorf("unexpected bore or fillet R%g at (%g,%g), expected bore X %g", radius, x, y, s.Width/2)
			}
		}
	}
	if err := scanner.Err(); err != nil {
		return g, err
	}
	if len(faces) < 10 {
		return g, fmt.Errorf("incomplete plate with %d faces", len(faces))
	}
	if len(surfaces) != 0 {
		return g, fmt.Errorf("%d unused plate surfaces", len(surfaces))
	}
	if len(shell) != len(faces) {
		return g, fmt.Errorf("shell lists %d of %d plate faces", len(shell), len(faces))
	}
	for _, id := range shell {
		if !faces[id] {
			return g, fmt.Errorf("unknown or repeated shell face %s", id)
		}
		delete(faces, id)
	}
	for _, v := range planes {
		if len(v) > 0 {
			return g, fmt.Errorf("missing stock or blind plane %v", v)
		}
	}
	for _, w := range walls {
		if !w.wall || !w.bottom || !w.top {
			return g, fmt.Errorf("incomplete %s", w.name)
		}
	}
	bore, blind, corner := walls[0], walls[1], walls[2]
	area := (high[0]-low[0])*(high[1]-low[1]) - math.Pi*bore.radius*bore.radius - (1-math.Pi/4)*corner.radius*corner.radius
	volume := area*bore.height - math.Pi*blind.radius*blind.radius*blind.height
	want := (s.Width*40-9*math.Pi-(1-math.Pi/4)*s.Fillet*s.Fillet)*s.Thickness - 16*math.Pi
	if math.Abs(volume-want) > 1e-4 {
		return g, fmt.Errorf("analytic volume %g, want %g", volume, want)
	}
	return plate{len(shell), bore.x, bore.height, blind.height, corner.radius, volume}, nil
}
