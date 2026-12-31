// SPDX-License-Identifier: Apache-2.0

package main

import (
	"bytes"
	"compress/gzip"
	"encoding/base64"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func invoke(t *testing.T, data []byte, argv ...string) (int, string, string) {
	t.Helper()
	oldIn, oldOut, oldErr := os.Stdin, os.Stdout, os.Stderr
	defer func() { os.Stdin, os.Stdout, os.Stderr = oldIn, oldOut, oldErr }()
	temp := t.TempDir()
	stream := func(name string) *os.File {
		f, err := os.Create(filepath.Join(temp, name))
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { f.Close() })
		return f
	}
	os.Stdin, os.Stdout, os.Stderr = stream("in"), stream("out"), stream("err")
	if _, err := os.Stdin.Write(data); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stdin.Seek(0, 0); err != nil {
		t.Fatal(err)
	}
	status := run(argv)
	return status, read(t, os.Stdout.Name()), read(t, os.Stderr.Name())
}

func read(t *testing.T, name string) string {
	t.Helper()
	b, err := os.ReadFile(name)
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

func put(t *testing.T, name string, b []byte) {
	t.Helper()
	if err := os.WriteFile(name, b, 0644); err != nil {
		t.Fatal(err)
	}
}

func gzData(t *testing.T, s string) []byte {
	t.Helper()
	var b bytes.Buffer
	w := gzip.NewWriter(&b)
	if _, err := io.WriteString(w, s); err != nil {
		t.Fatal(err)
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return b.Bytes()
}

func TestDispatchAndStreams(t *testing.T) {
	bzip, err := base64.StdEncoding.DecodeString("QlpoOTFBWSZTWcuDOFYAAAFFgEAQCAAAAIAgIAAhg0GaAlxxdyRThQkMuDOFYA==")
	if err != nil {
		t.Fatal(err)
	}
	gz := gzData(t, "ab\x00\n")
	members := append(bytes.Clone(gz), gz...)
	for _, tc := range []struct {
		cmd             string
		data            []byte
		code            int
		out, diagnostic string
	}{
		{"ZCat.EXE", members, 0, "ab\x00\nab\x00\n", ""},
		{"other gunzip -c -", append(members, make([]byte, 80)...), 0, "ab\x00\nab\x00\n", ""},
		{"gzip -dc", []byte("bad"), 1, "", "\ngzip: stdin: not in gzip format\n"},
		{"gzip -dcf", []byte("bad"), 0, "bad", ""},
		{"gzip --test", gz[:len(gz)-2], 1, "", "unexpected end of file"},
		{"gzip -dc", append(bytes.Clone(gz), "junk"...), 2, "ab\x00\n", "trailing garbage ignored"},
		{"bunzip2 -c", bzip, 0, "Coy\x00\n", ""}, {"bzcat", bzip, 0, "Coy\x00\n", ""},
		{"bzip2 -dt", bzip, 0, "", ""}, {"bzip2", nil, 1, "", "not supported"},
		{"bzcat", []byte("none"), 2, "", "not a bzip2 file"},
		{"unzip -", nil, 10, "", "Usage:"}, {"gzip --oops", nil, 1, "", "unrecognized option"},
		{"iconv -Q", nil, 64, "", "invalid option"},
	} {
		t.Run(tc.cmd, func(t *testing.T) {
			status, out, diag := invoke(t, tc.data, strings.Fields(tc.cmd)...)
			if status != tc.code || out != tc.out || !strings.Contains(diag, tc.diagnostic) || tc.diagnostic == "" && diag != "" {
				t.Fatalf("status=%d stdout=%q stderr=%q", status, out, diag)
			}
		})
	}
}

func TestGzipFiles(t *testing.T) {
	t.Chdir(t.TempDir())
	when := time.Unix(1600000000, 0)
	put(t, "한글.txt", []byte("line\n"))
	if err := os.Chtimes("한글.txt", when, when); err != nil {
		t.Fatal(err)
	}
	if status, _, diag := invoke(t, nil, "gzip", "-k9", "한글.txt"); status != 0 {
		t.Fatal(diag)
	}
	if err := os.Rename("한글.txt.gz", "other.gz"); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes("other.gz", time.Now(), time.Now()); err != nil {
		t.Fatal(err)
	}
	if status, _, diag := invoke(t, nil, "gunzip", "-N", "other.gz"); status != 2 || !strings.Contains(diag, "not overwritten") {
		t.Fatalf("%d %q", status, diag)
	}
	if status, _, diag := invoke(t, nil, "gunzip", "-Nf", "other.gz"); status != 0 {
		t.Fatal(diag)
	}
	fi, err := os.Stat("한글.txt")
	if err != nil || !fi.ModTime().Equal(when) || read(t, "한글.txt") != "line\n" {
		t.Fatalf("%v %v", fi, err)
	}
	if _, err = os.Stat("other.gz"); !os.IsNotExist(err) {
		t.Fatal("source retained")
	}
	put(t, "old.gz", gzData(t, "new")[:12])
	put(t, "old", []byte("keep"))
	if status, _, _ := invoke(t, nil, "gunzip", "-f", "old.gz"); status != 1 || read(t, "old") != "keep" {
		t.Fatal("failed conversion replaced destination")
	}
}

func TestSuffix(t *testing.T) {
	o := gzOptions{suffix: ".compressed"}
	for in, want := range map[string]string{"a.tgz": "a.tar", "file.compressed": "file", "a.GZ": "a", "a.tar.gz": "a.tar", "f": "f"} {
		if got, _ := o.strip(in); got != want {
			t.Errorf("%s -> %s", in, got)
		}
	}
}
