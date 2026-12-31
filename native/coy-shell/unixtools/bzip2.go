// SPDX-License-Identifier: Apache-2.0

package main

import (
	"bufio"
	"compress/bzip2"
	"fmt"
	"io"
	"os"
	"strings"
)

type bzOptions struct {
	name                                         string
	decompress, stdout, keep, force, test, quiet bool
}

func runBzip(name string, args []string) int {
	o := bzOptions{name: name, decompress: name != "bzip2"}
	long := map[string]byte{"decompress": 'd', "stdout": 'c', "force": 'f', "keep": 'k', "test": 't', "quiet": 'q', "compress": 'z'}
	files, problem := parseOptions(args, "dckftqz123456789", "", long, func(c byte, _ string) {
		switch c {
		case 'd', 'z':
			o.decompress = c == 'd'
		case 'c':
			o.stdout = true
		case 'k':
			o.keep = true
		case 'f':
			o.force = true
		case 't':
			o.test = true
		case 'q':
			o.quiet = true
		}
	})
	if problem != "" {
		for _, a := range args {
			if len(a) < 2 || a[0] != '-' {
				continue
			}
			bad := strings.Trim(a[1:], "dckftqz123456789") != ""
			if strings.HasPrefix(a, "--") {
				_, ok := long[a[2:]]
				bad = !ok
			}
			if bad {
				fmt.Fprintf(os.Stderr, "%s: Bad flag `%s'\n", name, a)
				break
			}
		}
		fmt.Fprintf(os.Stderr, bzipUsage, name)
		return 1
	}
	if name == "bzcat" {
		for _, file := range files {
			if !stdinName(file) {
				o.stdout = true
				break
			}
		}
	}
	if o.test && o.stdout {
		fmt.Fprintf(os.Stderr, "%s: -c and -t cannot be used together.\n", name)
		return 1
	}
	if !o.decompress && !o.test {
		fmt.Fprintf(os.Stderr, "%s: compression is not supported\n", name)
		return 1
	}
	status := 0
	for _, file := range operands(files) {
		status = max(status, o.process(file))
	}
	if o.test && status == 2 && !o.quiet {
		fmt.Fprint(os.Stderr, "\nYou can use the `bzip2recover' program to attempt to recover\ndata from undamaged sections of corrupted files.\n\n")
	}
	return status
}

func (o bzOptions) output(file string) string {
	for _, s := range []string{".bz2", ".bz", ".tbz2", ".tbz"} {
		if stem, ok := strings.CutSuffix(file, s); ok {
			if strings.HasPrefix(s, ".t") {
				stem += ".tar"
			}
			return stem
		}
	}
	if !o.quiet {
		fmt.Fprintf(os.Stderr, "%s: Can't guess original name for %s -- using %s.out\n", o.name, file, file)
	}
	return file + ".out"
}

func (o bzOptions) process(file string) int {
	f, err := input(file)
	if err != nil {
		noun := "input file"
		if o.test {
			noun = "input"
		}
		fmt.Fprintf(os.Stderr, "%s: Can't open %s %s: %s.\n", o.name, noun, file, message(err))
		return 1
	}
	defer closeInput(f)
	if f == os.Stdin {
		file = "(stdin)"
	}
	var dest string
	if !o.test && !o.stdout && f != os.Stdin {
		dest = o.output(file)
		if _, err := os.Lstat(NativePath(dest)); err == nil && !o.force {
			fmt.Fprintf(os.Stderr, "%s: Output file %s already exists.\n", o.name, dest)
			return 1
		}
	}
	r := bufio.NewReader(f)
	magic, _ := r.Peek(3)
	var reader io.Reader = bzip2.NewReader(r)
	if string(magic) != "BZh" {
		if o.test {
			fmt.Fprintf(os.Stderr, "%s: %s: bad magic number (file not created by bzip2)\n", o.name, file)
			return 2
		}
		if !o.force {
			fmt.Fprintf(os.Stderr, "%s: %s is not a bzip2 file.\n", o.name, file)
			return 2
		}
		reader = r
	}
	return o.decode(f, reader, file, dest)
}

func (o bzOptions) decode(f *os.File, reader io.Reader, file, dest string) int {
	var err, dataErr error
	write := func(w io.Writer) error {
		_, dataErr = io.Copy(w, reader)
		if dataErr == bzip2.StructuralError("bad magic value in continuation file") {
			if !o.quiet {
				fmt.Fprintf(os.Stderr, "\n%s: %s: trailing garbage after EOF ignored\n", o.name, file)
			}
			return nil
		}
		return dataErr
	}
	switch {
	case o.test:
		err = write(io.Discard)
	case dest == "":
		err = write(os.Stdout)
	default:
		var fi os.FileInfo
		fi, err = f.Stat()
		if err == nil {
			err = replaceFile(dest, fi.Mode(), fi.ModTime(), write)
		}
		if err == nil && !o.keep {
			f.Close()
			err = os.Remove(NativePath(file))
		}
	}
	if err != nil {
		text := message(err)
		if o.test && dataErr != nil {
			text = "data integrity (CRC) error in data"
			if dataErr == io.ErrUnexpectedEOF || dataErr == io.EOF {
				text = "file ends unexpectedly"
			}
		}
		fmt.Fprintf(os.Stderr, "%s: %s: %s\n", o.name, file, text)
		if dataErr != nil {
			return 2
		}
		return 1
	}
	return 0
}

// Scripts can distinguish an invalid switch by the reference usage diagnostic.
const bzipUsage = "bzip2, a block-sorting file compressor.  Version 1.0.8, 13-Jul-2019.\n" +
	"\n" +
	"   usage: %s [flags and input files in any order]\n" +
	"\n" +
	"   -h --help           print this message\n" +
	"   -d --decompress     force decompression\n" +
	"   -z --compress       force compression\n" +
	"   -k --keep           keep (don't delete) input files\n" +
	"   -f --force          overwrite existing output files\n" +
	"   -t --test           test compressed file integrity\n" +
	"   -c --stdout         output to standard out\n" +
	"   -q --quiet          suppress noncritical error messages\n" +
	"   -v --verbose        be verbose (a 2nd -v gives more)\n" +
	"   -L --license        display software version & license\n" +
	"   -V --version        display software version & license\n" +
	"   -s --small          use less memory (at most 2500k)\n" +
	"   -1 .. -9            set block size to 100k .. 900k\n" +
	"   --fast              alias for -1\n" +
	"   --best              alias for -9\n" +
	"\n" +
	"   If invoked as `bzip2', default action is to compress.\n" +
	"              as `bunzip2',  default action is to decompress.\n" +
	"              as `bzcat', default action is to decompress to stdout.\n" +
	"\n" +
	"   If no file names are given, bzip2 compresses or decompresses\n" +
	"   from standard input to standard output.  You can combine\n" +
	"   short flags, so `-v -4' means the same as -v4 or -4v, &c.\n" +
	"\n"
