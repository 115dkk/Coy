// SPDX-License-Identifier: Apache-2.0

package main

import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

func shellRoot() string {
	if runtime.GOOS != "windows" {
		return ""
	}
	return os.Getenv("WINUXSH_ROOT")
}

// Bash leaves paths alone because it cannot tell them from patterns.
func NativePath(name string) string {
	root := shellRoot()
	if root == "" || !strings.HasPrefix(name, "/") || strings.HasPrefix(name, "//") {
		return name
	}
	switch {
	case name == "/dev/null":
		return "NUL"
	case len(name) >= 2 && (len(name) == 2 || name[2] == '/') && (name[1]|32) >= 'a' && (name[1]|32) <= 'z':
		return strings.ToUpper(name[1:2]) + ":/" + strings.TrimPrefix(name[2:], "/")
	case name == "/tmp" || strings.HasPrefix(name, "/tmp/"):
		return filepath.Join(os.TempDir(), filepath.FromSlash(name[4:]))
	}
	return filepath.Join(root, filepath.FromSlash(name))
}

func stdinName(s string) bool { return s == "-" || s == "/dev/stdin" && shellRoot() != "" }

func stdoutName(s string) bool { return s == "-" || s == "/dev/stdout" && shellRoot() != "" }

func input(name string) (*os.File, error) {
	if stdinName(name) {
		return os.Stdin, nil
	}
	return os.Open(NativePath(name))
}

func closeInput(f *os.File) {
	if f != os.Stdin {
		f.Close()
	}
}

func operands(files []string) []string {
	if len(files) == 0 {
		return []string{"-"}
	}
	return files
}

func message(err error) string {
	var p *os.PathError
	if errors.As(err, &p) {
		err = p.Err
	}
	if errors.Is(err, os.ErrNotExist) {
		return "No such file or directory"
	}
	s := err.Error()
	return strings.ToUpper(s[:1]) + s[1:]
}

func parseOptions(args []string, flags, values string, long map[string]byte, apply func(byte, string)) ([]string, string) {
	var files []string
	for len(args) > 0 {
		a := args[0]
		args = args[1:]
		if a == "--" {
			return append(files, args...), ""
		}
		if len(a) < 2 || a[0] != '-' {
			files = append(files, a)
			continue
		}
		if a[1] == '-' {
			key, val, attached := strings.Cut(a[2:], "=")
			flag, ok := long[key]
			if !ok {
				return nil, fmt.Sprintf("unrecognized option '%s'", a)
			}
			if strings.IndexByte(values, flag) >= 0 {
				if !attached {
					if len(args) == 0 {
						return nil, fmt.Sprintf("option '--%s' requires an argument", key)
					}
					val, args = args[0], args[1:]
				}
			} else if attached {
				return nil, fmt.Sprintf("option '--%s' doesn't allow an argument", key)
			}
			apply(flag, val)
			continue
		}
		for rest := a[1:]; rest != ""; {
			flag := rest[0]
			rest = rest[1:]
			val := ""
			if strings.IndexByte(values, flag) >= 0 {
				if rest != "" {
					val, rest = rest, ""
				} else if len(args) > 0 {
					val, args = args[0], args[1:]
				} else {
					return nil, fmt.Sprintf("option requires an argument -- '%c'", flag)
				}
			} else if strings.IndexByte(flags, flag) < 0 {
				return nil, fmt.Sprintf("invalid option -- '%c'", flag)
			}
			apply(flag, val)
		}
	}
	return files, ""
}

// A bad trailer must not destroy either the source or an existing destination.
func replaceFile(dest string, mode os.FileMode, stamp time.Time, write func(io.Writer) error) error {
	target := NativePath(dest)
	f, err := os.CreateTemp(filepath.Dir(target), ".coy-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	w := bufio.NewWriter(f)
	err = write(w)
	if err == nil {
		err = w.Flush()
	}
	if err == nil {
		err = f.Chmod(mode.Perm())
	}
	if e := f.Close(); err == nil {
		err = e
	}
	if err == nil && !stamp.IsZero() {
		err = os.Chtimes(f.Name(), stamp, stamp)
	}
	if err != nil {
		return err
	}
	return os.Rename(f.Name(), target)
}
