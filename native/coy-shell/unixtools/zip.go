// SPDX-License-Identifier: Apache-2.0

package main

import (
	"archive/zip"
	"bufio"
	"bytes"
	"compress/flate"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"
	"time"
)

type zipOptions struct {
	patterns
	recursive, quiet, junk, update, noExtra, links, noDirs, readNames bool
	level                                                             int
	archive                                                           string
	log                                                               io.Writer
	entries                                                           []zipEntry
	seen                                                              map[string]string
	old                                                               map[string]*zip.File
	filtered                                                          bool
	reports                                                           []zipReport
}

type zipReport struct {
	header *zip.FileHeader
	verb   string
}

type zipEntry struct {
	file, name string
	info       os.FileInfo
}

func (o *zipOptions) parse(args []string) ([]string, string) {
	var files []string
	var list *[]string
	literal := false
	for _, a := range args {
		if !literal && a == "--" {
			literal = true
			list = nil
			continue
		}
		if !literal && len(a) > 1 && a[0] == '-' {
			var problem string
			list, problem = o.switches(a, len(files) > 0)
			if problem != "" {
				return nil, problem
			}
		} else if list != nil {
			if a == "@" {
				list = nil
			} else {
				*list = append(*list, a)
			}
		} else if o.archive == "" {
			o.archive = a
		} else {
			files = append(files, a)
		}
	}
	if o.readNames {
		s := bufio.NewScanner(os.Stdin)
		for s.Scan() {
			if s.Text() != "" {
				files = append(files, s.Text())
			}
		}
		if s.Err() != nil {
			return nil, s.Err().Error()
		}
	}
	if o.archive == "" {
		o.archive = "-"
		files = []string{"-"}
	}
	if stdoutName(o.archive) {
		o.log = os.Stderr
	} else if filepath.Ext(o.archive) == "" {
		o.archive += ".zip"
	}
	return files, ""
}

func (o *zipOptions) switches(a string, haveFiles bool) (*[]string, string) {
	var list *[]string
	if a[1] == '-' {
		key, _, _ := strings.Cut(a[2:], "=")
		return nil, fmt.Sprintf("long option '%s' not supported", key)
	}
	for i := 1; i < len(a); i++ {
		switch c := a[i]; c {
		case 'r':
			o.recursive = true
		case 'q':
			o.quiet = true
		case 'j':
			o.junk = true
		case 'u':
			o.update = true
		case 'X':
			o.noExtra = true
		case 'y':
			o.links = true
		case 'D':
			o.noDirs = true
		case '@':
			o.readNames = true
		case 'x', 'i':
			if !haveFiles && !o.readNames {
				return nil, "nothing to select from"
			}
			list = &o.exclude
			if c == 'i' {
				list = &o.include
			}
			if i+1 < len(a) {
				*list = append(*list, a[i+1:])
				i = len(a)
				list = nil
			}
		default:
			if c < '0' || c > '9' {
				return nil, fmt.Sprintf("short option '%c' not supported", c)
			}
			o.level = int(c - '0')
		}
	}
	return list, ""
}

func (o *zipOptions) warn(format string, args ...any) {
	if !o.quiet {
		fmt.Fprintf(o.log, "\tzip warning: "+format+"\n", args...)
	}
}

func (o *zipOptions) invalid(problem string) int {
	fmt.Fprintf(o.log, "\nzip error: Invalid command arguments (%s)\n", problem)
	return 16
}

func runZip(args []string) int {
	o := zipOptions{log: os.Stdout, level: 6, seen: make(map[string]string), old: make(map[string]*zip.File)}
	files, problem := o.parse(args)
	if problem != "" {
		return o.invalid(problem)
	}
	var prev *zip.ReadCloser
	mode := os.FileMode(0644)
	if !stdoutName(o.archive) {
		file := NativePath(o.archive)
		if fi, err := os.Stat(file); err == nil {
			mode = fi.Mode()
			prev, err = zip.OpenReader(file)
			if err != nil {
				fmt.Fprintf(o.log, "\nzip error: Zip file structure invalid (%s)\n", o.archive)
				return 3
			}
			defer prev.Close()
			all := o.update && len(files) == 0
			for _, f := range prev.File {
				name := memberName(f)
				o.old[name] = f
				if all && safeMember(name) {
					files = append(files, name)
				}
			}
		} else if o.update {
			o.warn("%s not found or empty", o.archive)
		}
	}
	for _, file := range files {
		if problem := o.collect(file, nil); problem != "" {
			return o.invalid(problem)
		}
	}
	if len(o.entries) == 0 {
		if o.update {
			return 12
		}
		if !o.filtered {
			fmt.Fprintf(o.log, "\nzip error: Nothing to do! (%s)\n", o.archive)
			return 12
		}
		if prev != nil {
			return 0
		}
		o.warn("zip file empty")
	}
	write := func(w io.Writer) error { return o.writeArchive(w, prev) }
	var err error
	if stdoutName(o.archive) {
		err = write(os.Stdout)
	} else {
		err = replaceFile(o.archive, mode, time.Time{}, write)
	}
	if err != nil {
		fmt.Fprintf(o.log, "\nzip error: Could not write to output file (%s: %s)\n", o.archive, message(err))
		return 15
	}
	o.report()
	return 0
}

func (o *zipOptions) writeArchive(w io.Writer, prev *zip.ReadCloser) error {
	zw := zip.NewWriter(w)
	zw.RegisterCompressor(zip.Deflate, func(dst io.Writer) (io.WriteCloser, error) { return flate.NewWriter(dst, o.level) })
	if prev != nil {
		defer prev.Close()
		if err := zw.SetComment(prev.Comment); err != nil {
			return err
		}
		pending := make(map[string]zipEntry)
		for _, e := range o.entries {
			pending[e.name] = e
		}
		for _, f := range prev.File {
			if e, ok := pending[memberName(f)]; ok {
				if err := o.add(zw, e, true); err != nil {
					return err
				}
			} else if err := zw.Copy(f); err != nil {
				return err
			}
		}
	}
	for _, e := range o.entries {
		if o.old[e.name] == nil {
			if err := o.add(zw, e, false); err != nil {
				return err
			}
		}
	}
	return zw.Close()
}

func zipName(file string) string {
	file = strings.TrimPrefix(file, filepath.VolumeName(file))
	return strings.TrimPrefix(path.Clean("/"+strings.ReplaceAll(file, "\\", "/")), "/")
}

func (o *zipOptions) collect(file string, parents []os.FileInfo) string {
	var fi os.FileInfo
	name := zipName(file)
	if stdinName(file) {
		name = "-"
	} else {
		stat := os.Stat
		if o.links {
			stat = os.Lstat
		}
		var err error
		fi, err = stat(NativePath(file))
		if err != nil {
			o.warn("name not matched: %s", file)
			return ""
		}
		if !stdoutName(o.archive) {
			if target, err := os.Stat(NativePath(o.archive)); err == nil && os.SameFile(fi, target) {
				return ""
			}
		}
		if fi.IsDir() {
			for _, p := range parents {
				if os.SameFile(p, fi) {
					return ""
				}
			}
			if !o.noDirs && !o.junk && name != "" {
				if problem := o.queue(zipEntry{file, name + "/", fi}); problem != "" {
					return problem
				}
			}
			if !o.recursive {
				return ""
			}
			d, err := os.Open(NativePath(file))
			if err != nil {
				return err.Error()
			}
			children, err := d.Readdirnames(-1)
			d.Close()
			if err != nil {
				return err.Error()
			}
			for _, child := range children {
				if problem := o.collect(strings.TrimSuffix(file, "/")+"/"+child, append(parents, fi)); problem != "" {
					return problem
				}
			}
			return ""
		}
		if !fi.Mode().IsRegular() && fi.Mode()&os.ModeSymlink == 0 {
			return ""
		}
	}
	if o.junk {
		name = path.Base(name)
	}
	return o.queue(zipEntry{file, name, fi})
}

func (o *zipOptions) queue(e zipEntry) string {
	if !o.selected(e.name) {
		o.filtered = true
		return ""
	}
	if prev, ok := o.seen[e.name]; ok {
		if filepath.Clean(prev) == filepath.Clean(e.file) {
			return ""
		}
		o.warn("  first full name: %s\n                      second full name: %s\n                     name in zip file repeated: %s\n                     this may be a result of using -j", prev, e.file, e.name)
		return "cannot repeat names in zip file"
	}
	o.seen[e.name] = e.file
	if old := o.old[e.name]; o.update && old != nil && e.info != nil && e.info.ModTime().Unix() <= old.Modified.Unix() {
		return ""
	}
	o.entries = append(o.entries, e)
	return ""
}

func (o *zipOptions) add(zw *zip.Writer, e zipEntry, update bool) error {
	h := &zip.FileHeader{Name: e.name, Modified: time.Now(), Flags: 0x800}
	h.SetMode(0644)
	var r io.Reader = os.Stdin
	if e.info != nil {
		h.SetMode(e.info.Mode())
		h.Modified = e.info.ModTime()
		switch {
		case e.info.IsDir():
			r = strings.NewReader("")
		case e.info.Mode()&os.ModeSymlink != 0:
			link, err := os.Readlink(NativePath(e.file))
			if err != nil {
				return err
			}
			r = strings.NewReader(link)
		default:
			f, err := input(e.file)
			if err != nil {
				return err
			}
			defer f.Close()
			r = f
		}
	}
	if o.noExtra {
		h.SetModTime(h.Modified)
		h.Modified = time.Time{}
	}
	if o.level != 0 && (e.info == nil || e.info.Mode().IsRegular()) {
		h.Method = zip.Deflate
	}
	return o.writeEntry(zw, h, r, update)
}

func (o *zipOptions) writeEntry(zw *zip.Writer, h *zip.FileHeader, r io.Reader, update bool) error {
	// For small inputs avoid expanding the file just to store it compressed.
	if h.Method == zip.Deflate && !stdoutName(o.archive) {
		sample, err := io.ReadAll(io.LimitReader(r, 32769))
		if err != nil {
			return err
		}
		if len(sample) <= 32768 {
			var compressed bytes.Buffer
			z, err := flate.NewWriter(&compressed, o.level)
			if err != nil {
				return err
			}
			if _, err = z.Write(sample); err != nil {
				return err
			}
			if err = z.Close(); err != nil {
				return err
			}
			if compressed.Len() >= len(sample) {
				h.Method = zip.Store
			}
		}
		r = io.MultiReader(bytes.NewReader(sample), r)
	}
	dst, err := zw.CreateHeader(h)
	if err != nil {
		return err
	}
	if _, err = io.Copy(dst, r); err != nil {
		return err
	}
	if !o.quiet {
		verb := "  adding"
		if update {
			verb = "updating"
		}
		o.reports = append(o.reports, zipReport{h, verb})
	}
	return nil
}

// The writer fills the final sizes only after closing the member.
func (o *zipOptions) report() {
	for _, item := range o.reports {
		h := item.header
		fmt.Fprintf(o.log, "%s: %s ", item.verb, h.Name)
		if h.Method == zip.Store {
			fmt.Fprintln(o.log, "(stored 0%)")
		} else {
			fmt.Fprintf(o.log, "(deflated %d%%)\n", percent(h.UncompressedSize64, h.CompressedSize64))
		}
	}
}
