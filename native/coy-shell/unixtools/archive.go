// SPDX-License-Identifier: Apache-2.0

package main

import (
	"archive/zip"
	"path"
	"strings"
	"unicode/utf8"

	"golang.org/x/text/encoding/charmap"
	"golang.org/x/text/encoding/korean"
)

func memberName(f *zip.File) string {
	if f.Flags&0x800 != 0 || utf8.ValidString(f.Name) {
		return f.Name
	}
	s, err := korean.EUCKR.NewDecoder().String(f.Name)
	if err != nil || strings.ContainsRune(s, utf8.RuneError) {
		s, _ = charmap.CodePage437.NewDecoder().String(f.Name)
	}
	return s
}

type patterns struct {
	include, exclude []string
	fold             bool
	matched          map[string]bool
}

func (p patterns) any(name string, patterns []string) bool {
	// Unlike path.Match, Info-ZIP wildcards cross directory boundaries.
	name = strings.ReplaceAll(name, "/", "\x00")
	if p.fold {
		name = strings.ToLower(name)
	}
	found := false
	for _, orig := range patterns {
		glob := strings.ReplaceAll(orig, "/", "\x00")
		glob = strings.ReplaceAll(glob, "[!", "[^")
		if p.fold {
			glob = strings.ToLower(glob)
		}
		if ok, _ := path.Match(glob, name); ok {
			found = true
			if p.matched != nil {
				p.matched[orig] = true
			}
		}
	}
	return found
}

func (p patterns) selected(name string) bool {
	return (len(p.include) == 0 || p.any(name, p.include)) && !p.any(name, p.exclude)
}

func percent(size, packed uint64) int {
	if size == 0 {
		return 0
	}
	return int(100.5 - 100*float64(packed)/float64(size))
}
