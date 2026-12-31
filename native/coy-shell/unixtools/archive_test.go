// SPDX-License-Identifier: Apache-2.0

package main

import (
	"archive/zip"
	"bytes"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"
)

type member struct {
	name, data string
	mode       os.FileMode
}

func fixture(t *testing.T, entries []member) []byte {
	t.Helper()
	var b bytes.Buffer
	z := zip.NewWriter(&b)
	for _, e := range entries {
		h := &zip.FileHeader{Name: e.name, Modified: time.Unix(1700000000, 0)}
		h.SetMode(e.mode)
		w, err := z.CreateHeader(h)
		if err != nil {
			t.Fatal(err)
		}
		if _, err = io.WriteString(w, e.data); err != nil {
			t.Fatal(err)
		}
	}
	if err := z.Close(); err != nil {
		t.Fatal(err)
	}
	return b.Bytes()
}

func TestSafeExtraction(t *testing.T) {
	t.Chdir(t.TempDir())
	for _, d := range []string{"out", "outside", "out/inside"} {
		if err := os.Mkdir(d, 0755); err != nil {
			t.Fatal(err)
		}
	}
	put(t, "outside/file", []byte("original"))
	if err := os.Link("outside/file", "out/hard"); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("../outside", "out/preexisting"); err != nil {
		t.Skip(err)
	}
	abs, err := filepath.Abs("outside/abs")
	if err != nil {
		t.Fatal(err)
	}
	entries := []member{
		{"../outside/file", "bad", 0644}, {abs, "bad", 0644}, {"C:/file", "bad", 0644},
		{"..\\outside\\file", "bad", 0644}, {"preexisting/file", "bad", 0644},
		{"link", "inside", os.ModeSymlink | 0777}, {"link/bypass", "bad", 0644},
		{"badlink", "../outside", os.ModeSymlink | 0777}, {"badlink/file", "bad", 0644},
		{"hard", "safe", 0644}, {"ok/run", "#!/bin/sh\n", 0755},
	}
	put(t, "zip.zip", fixture(t, entries))
	status, _, diag := invoke(t, nil, "unzip", "-oq", "zip", "-d", "out")
	if status != 1 || !strings.Contains(diag, "warning") {
		t.Fatalf("status=%d %s", status, diag)
	}
	if read(t, "outside/file") != "original" || read(t, "out/hard") != "safe" {
		t.Fatal("hard link followed")
	}
	for _, file := range []string{"outside/abs", "out/inside/bypass"} {
		if _, err := os.Stat(file); !os.IsNotExist(err) {
			t.Errorf("unexpected path %s: %v", file, err)
		}
	}
	// Windows cannot be asked for the name "C:", and what was written under it would lie in a file "C".
	files, err := os.ReadDir("out")
	if err != nil {
		t.Fatal(err)
	}
	for _, file := range files {
		if strings.HasPrefix(file.Name(), "C") {
			t.Errorf("unexpected file %s", file.Name())
		}
	}
	fi, err := os.Stat("out/ok/run")
	if err != nil || runtime.GOOS != "windows" && fi.Mode()&0111 == 0 || fi.ModTime().Unix() != 1700000000 {
		t.Fatalf("mode/time: %v, %v", fi, err)
	}
}

func TestUnsafeEvenWhenFlattened(t *testing.T) {
	t.Chdir(t.TempDir())
	for _, name := range []string{"../bad", "d/../bad", "d\\bad", "/bad", "C:bad", "sub/a:bad", "d/.. /bad"} {
		put(t, "bad.zip", fixture(t, []member{{name, "bad", 0644}}))
		if status, _, _ := invoke(t, nil, "unzip", "-ojq", "bad.zip", "-d", "out"); status != 1 {
			t.Errorf("%q status %d", name, status)
		}
	}
	if files, err := os.ReadDir("out"); err != nil || len(files) != 0 {
		t.Fatalf("%v %v", files, err)
	}
}

func TestArchiveNames(t *testing.T) {
	t.Chdir(t.TempDir())
	put(t, "names.zip", fixture(t, []member{{"\xc7\xd1\xb1\xdb.txt", "KR", 0644}, {"\x82.txt", "437", 0644}, {"dir/file.txt", "A", 0644}}))
	for _, tc := range []struct {
		args, output string
		code         int
	}{
		{"-Z1 names", "한글.txt\né.txt\ndir/file.txt\n", 0},
		{"-pC names *.TXT -x dir/*", "KR437", 0},
		{"-p names dir/[a-f]?le.*", "A", 0},
		{"-p names missing", "", 11},
	} {
		status, out, diag := invoke(t, nil, append([]string{"unzip"}, strings.Fields(tc.args)...)...)
		if status != tc.code || out != tc.output {
			t.Errorf("%s: %d %q %q", tc.args, status, out, diag)
		}
	}
}

func TestZipUpdates(t *testing.T) {
	t.Chdir(t.TempDir())
	if err := os.Mkdir("dir", 0755); err != nil {
		t.Fatal(err)
	}
	put(t, "dir/한글.txt", []byte("one"))
	put(t, "dir/skip.bin", []byte("skip"))
	if status, _, diag := invoke(t, nil, "zip", "-rqX", "test", "./dir", "-x", "*.bin"); status != 0 {
		t.Fatal(diag)
	}
	z, err := zip.OpenReader("test.zip")
	if err != nil {
		t.Fatal(err)
	}
	if len(z.File) != 2 || z.File[0].Name != "dir/" || z.File[1].Name != "dir/한글.txt" || z.File[1].Flags&0x800 == 0 || len(z.File[1].Extra) != 0 {
		t.Errorf("headers: %+v", z.File)
	}
	z.Close()
	put(t, "second", []byte(strings.Repeat("word", 10000)))
	status, out, diag := invoke(t, []byte("second\n"), "zip", "-@", "test")
	if status != 0 || !strings.Contains(out, "deflated") || strings.Contains(out, "deflated 0%") {
		t.Fatalf("%d %s %s", status, out, diag)
	}
	if status, out, _ := invoke(t, nil, "unzip", "-Z1", "test"); status != 0 || out != "dir/\ndir/한글.txt\nsecond\n" {
		t.Fatalf("%d %s", status, out)
	}
	put(t, "second", []byte("new"))
	stamp := time.Now().Add(time.Hour)
	if err := os.Chtimes("second", stamp, stamp); err != nil {
		t.Fatal(err)
	}
	if status, _, diag := invoke(t, nil, "zip", "-qu", "test"); status != 0 {
		t.Fatalf("%d %s", status, diag)
	}
	if status, out, _ := invoke(t, nil, "unzip", "-p", "test", "second"); status != 0 || out != "new" {
		t.Fatalf("%d %q", status, out)
	}
}

func TestCRC(t *testing.T) {
	t.Chdir(t.TempDir())
	b := fixture(t, []member{{"file", "payload", 0644}})
	b[bytes.Index(b, []byte("payload"))] ^= 1
	put(t, "bad.zip", b)
	if status, _, _ := invoke(t, nil, "unzip", "-t", "bad"); status != 2 {
		t.Fatalf("status=%d", status)
	}
}

// A project folder may itself be a link or lie below one. Only the archive must not lead anywhere else.
func TestDestinationSymlink(t *testing.T) {
	t.Chdir(t.TempDir())
	if err := os.Mkdir("project", 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("project", "way"); err != nil {
		t.Skip(err)
	}
	put(t, "x.zip", fixture(t, []member{{"f", "text", 0644}}))
	for _, dir := range []string{"way", "way/sub"} {
		if status, _, diag := invoke(t, nil, "unzip", "-qo", "x", "-d", dir); status != 0 {
			t.Fatalf("%s status %d %s", dir, status, diag)
		}
	}
	for _, name := range []string{"project/f", "project/sub/f"} {
		if b, err := os.ReadFile(name); err != nil || string(b) != "text" {
			t.Fatalf("%s %q %v", name, b, err)
		}
	}
}
