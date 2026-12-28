package main

import (
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"syscall"
	"testing"
	"time"
)

// Synthetic inputs to the native evidence parser live only in test temp directories
func sampleEvidence(t *testing.T, exports string) (runner, nativeEvidence) {
	t.Helper()
	pack, dir := t.TempDir(), t.TempDir()
	app, err := appFor("fusion", pack)
	if err != nil {
		t.Fatal(err)
	}
	r := runner{application: app, dir: dir}
	e := nativeEvidence{Schema: 2, App: "fusion", Version: "test", Native: true, OK: true, Hashes: map[string]string{}}
	add := func(name string, data []byte) {
		write(t, filepath.Join(dir, name), data)
		e.Hashes[name] = fmt.Sprintf("%x", sha256.Sum256(data))
	}
	input := []byte("synthetic pack input")
	write(t, r.input, input)
	add("input.f3d", input)
	for _, s := range plan() {
		e.States = append(e.States, reopened{s.Name, map[string]float64{
			"width": s.Width, "depth": 40, "thickness": s.Thickness,
			"fillet": s.Fillet, "half": s.Width / 2, "rounding": s.Fillet,
		}})
		for _, ext := range []string{".f3d", ".step"} {
			name := s.Name + ext
			data := []byte(name)
			if exports != "" {
				data = read(t, filepath.Join(exports, name))
			}
			add(name, data)
		}
	}
	return r, e
}

func nativeArgs(t *testing.T, r runner, e nativeEvidence) []string {
	t.Helper()
	data, err := json.Marshal(e)
	if err != nil {
		t.Fatal(err)
	}
	write(t, filepath.Join(r.dir, "native.json"), data)
	return []string{"-mode", "native", "-pack", filepath.Dir(r.input), "-dir", r.dir, "-cli", r.cli}
}

func TestNativeEvidence(t *testing.T) {
	for _, tc := range []struct{ name, want string }{
		{"complete", ""}, {"failed", "workflow failed"}, {"missing", "incomplete native"},
		{"swapped", "expected reopen"}, {"stale", "width reopened half"},
		{"changed part", "restored.f3d: missing or mismatched SHA-256"},
		{"changed STEP", "accepted.step: missing or mismatched SHA-256"},
		{"missing hash", "limit.step: missing or mismatched SHA-256"},
		{"input mismatch", "input SHA-256 differs"}, {"input copy", "byte-identical"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			r, e := sampleEvidence(t, "")
			switch tc.name {
			case "failed":
				e.OK = false
			case "missing":
				e.States = e.States[:5]
			case "swapped":
				e.States[1], e.States[2] = e.States[2], e.States[1]
			case "stale":
				e.States[1].MM["half"] = 30
			case "changed part":
				write(t, filepath.Join(r.dir, "restored.f3d"), []byte("changed"))
			case "changed STEP":
				write(t, filepath.Join(r.dir, "accepted.step"), []byte("changed"))
			case "missing hash":
				delete(e.Hashes, "limit.step")
			case "input mismatch":
				write(t, r.input, []byte("other input"))
			case "input copy":
				write(t, filepath.Join(r.dir, "nominal.f3d"), read(t, r.input))
				e.Hashes["nominal.f3d"] = e.Hashes["input.f3d"]
			}
			args := nativeArgs(t, r, e)
			var out report
			if tc.want == "" {
				if err := r.evidence(&out); err != nil || !out.Native || out.Version != "test" {
					t.Fatalf("valid manifest: %+v %v", out, err)
				}
				return
			}
			if err := run(&out, args); err == nil || !strings.Contains(err.Error(), tc.want) || out.Native {
				t.Fatalf("want %q, got %v", tc.want, err)
			}
		})
	}
}

func TestFusionBusy(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	request := filepath.Join(home, ".feruscad-plate-request")
	if err := os.Mkdir(request+".lock", 0700); err != nil {
		t.Fatal(err)
	}
	write(t, request, []byte("other run"))
	r := runner{dir: filepath.Join(home, "unused")}
	if err := r.fusion(time.Second); err == nil || !strings.Contains(err.Error(), "busy") {
		t.Fatalf("busy lock: %v", err)
	}
	if _, err := os.Stat(r.dir); !os.IsNotExist(err) || string(read(t, request)) != "other run" {
		t.Fatal("busy run changed output or request")
	}
}

func TestFusionInterrupt(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("Unix process signals")
	}
	if os.Getenv("PLATE_SIGNAL_CHILD") == "1" {
		home := os.Getenv("HOME")
		var out report
		err := run(&out, []string{"-mode", "fusion", "-pack", home, "-dir", filepath.Join(home, "run"), "-timeout", "5s"})
		if err == nil || !strings.Contains(err.Error(), "interrupted") {
			t.Fatalf("interruption: %v", err)
		}
		return
	}
	for _, sig := range []os.Signal{os.Interrupt, syscall.SIGTERM} {
		t.Run(sig.String(), func(t *testing.T) {
			home := t.TempDir()
			write(t, filepath.Join(home, "plate.f3d"), []byte("example"))
			cmd := exec.Command(os.Args[0], "-test.run=^TestFusionInterrupt$")
			cmd.Env = append(os.Environ(), "PLATE_SIGNAL_CHILD=1", "HOME="+home)
			cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
			if err := cmd.Start(); err != nil {
				t.Fatal(err)
			}
			t.Cleanup(func() {
				if cmd.ProcessState == nil {
					cmd.Process.Kill()
					cmd.Wait()
				}
			})
			request := filepath.Join(home, ".feruscad-plate-request")
			deadline := time.Now().Add(4 * time.Second)
			for {
				if _, err := os.Stat(request); err == nil {
					break
				}
				if time.Now().After(deadline) {
					t.Fatal("request not published")
				}
				time.Sleep(10 * time.Millisecond)
			}
			if err := cmd.Process.Signal(sig); err != nil {
				t.Fatal(err)
			}
			if err := cmd.Wait(); err != nil {
				t.Fatal(err)
			}
			for _, path := range []string{request, request + ".lock"} {
				if _, err := os.Stat(path); !os.IsNotExist(err) {
					t.Fatalf("left %s", path)
				}
			}
		})
	}
}
