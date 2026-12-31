// SPDX-License-Identifier: Apache-2.0

package main

import (
	"bufio"
	"compress/gzip"
	"encoding/binary"
	"errors"
	"fmt"
	"hash/crc32"
	"io"
	"os"
	"path/filepath"
	"strings"
	"time"
)

type gzOptions struct {
	decompress, stdout, keep, force, quiet, verbose, recurse, list, test bool
	save, restore                                                        bool
	suffix                                                               string
	level                                                                int
	totals                                                               gzStats
	listed                                                               int
	status                                                               int
}

type gzStats struct {
	packed, plain, overhead int64
	crc                     uint32
	stamp                   time.Time
	trailing                bool
}

var gzipLong = map[string]byte{
	"stdout": 'c', "to-stdout": 'c', "decompress": 'd', "uncompress": 'd',
	"keep": 'k', "force": 'f', "no-name": 'n', "name": 'N',
	"quiet": 'q', "verbose": 'v', "recursive": 'r', "list": 'l', "test": 't',
	"suffix": 'S', "best": '9', "fast": '1', "help": 'h', "version": 'V',
}

func runGzip(name string, args []string) int {
	o := gzOptions{decompress: name != "gzip", stdout: name == "zcat", suffix: ".gz", level: 6, save: true}
	var info byte
	files, problem := parseOptions(args, "cdkfnNqvrlthV123456789", "S", gzipLong, func(c byte, v string) {
		switch c {
		case 'c':
			o.stdout = true
		case 'd':
			o.decompress = true
		case 'k':
			o.keep = true
		case 'f':
			o.force = true
		case 'n', 'N':
			o.save = c == 'N'
			o.restore = o.save
		case 'q', 'v':
			o.quiet = c == 'q'
			o.verbose = !o.quiet
		case 'r':
			o.recurse = true
		case 'l', 't':
			o.list = o.list || c == 'l'
			o.test = !o.list
			o.stdout = true
			o.decompress = true
		case 'S':
			o.suffix = v
		case 'h', 'V':
			info = c
		default:
			o.level = int(c - '0')
		}
	})
	if problem != "" {
		fmt.Fprintf(os.Stderr, "gzip: %s\nTry `gzip --help' for more information.\n", problem)
		return 1
	}
	if info == 'V' {
		fmt.Println("gzip (Coy unixtools) 1")
		return 0
	}
	if info == 'h' {
		fmt.Println(gzipUsage)
		return 0
	}
	if o.suffix == "" {
		fmt.Fprintln(os.Stderr, "gzip: invalid suffix ''")
		return 1
	}
	for _, file := range operands(files) {
		o.visit(file)
	}
	if o.listed > 1 && !o.quiet {
		o.totals.row("(totals)", o.verbose)
	}
	return o.status
}

func (o *gzOptions) warn(format string, a ...any) {
	if !o.quiet {
		fmt.Fprintf(os.Stderr, "gzip: "+format+"\n", a...)
	}
	if o.status == 0 {
		o.status = 2
	}
}

func (o *gzOptions) fail(name string, err error) {
	fmt.Fprintf(os.Stderr, "gzip: %s: %s\n", name, message(err))
	o.status = 1
}

func (o *gzOptions) strip(name string) (string, bool) {
	for _, s := range []string{o.suffix, ".gz", ".tgz", ".taz", ".z", "-gz", "-z", "_z"} {
		if s != "" && len(filepath.Base(name)) > len(s) && strings.EqualFold(name[len(name)-len(s):], s) {
			stem := name[:len(name)-len(s)]
			if strings.EqualFold(s, ".tgz") || strings.EqualFold(s, ".taz") {
				stem += ".tar"
			}
			return stem, true
		}
	}
	return name, false
}

func (o *gzOptions) visit(name string) {
	if stdinName(name) {
		o.process(name, os.Stdin, nil)
		return
	}
	stat := os.Lstat
	if o.stdout || o.force {
		stat = os.Stat
	}
	fi, err := stat(NativePath(name))
	if _, known := o.strip(name); os.IsNotExist(err) && o.decompress && !known {
		for _, s := range []string{o.suffix, ".gz", ".z", "-z", ".Z"} {
			fi, err = stat(NativePath(name + s))
			if !os.IsNotExist(err) {
				name += s
				break
			}
		}
		if os.IsNotExist(err) {
			name += o.suffix
		}
	}
	if err != nil {
		o.fail(name, err)
		return
	}
	if fi.IsDir() {
		if !o.recurse {
			o.warn("%s is a directory -- ignored", name)
			return
		}
		entries, err := os.ReadDir(NativePath(name))
		if err != nil {
			o.fail(name, err)
			return
		}
		for _, e := range entries {
			if e.Type()&os.ModeSymlink == 0 {
				o.visit(strings.TrimSuffix(name, "/") + "/" + e.Name())
			}
		}
		return
	}
	if !fi.Mode().IsRegular() && !o.stdout {
		o.warn("%s: not a regular file -- ignored", name)
		return
	}
	f, err := input(name)
	if err != nil {
		o.fail(name, err)
		return
	}
	defer f.Close()
	o.process(name, f, fi)
}

func (o *gzOptions) process(name string, in *os.File, fi os.FileInfo) {
	dest, known := o.strip(name)
	pipe := o.stdout || fi == nil
	if fi == nil {
		name = "stdin"
		dest = "stdout"
	}
	var st gzStats
	if fi != nil {
		st.stamp = fi.ModTime()
	}
	var write func(io.Writer) error
	if !o.decompress {
		if !pipe && known && !o.force {
			if !o.quiet {
				fmt.Fprintf(os.Stderr, "gzip: %s already has %s suffix -- unchanged\n", name, filepath.Ext(name))
			}
			return
		}
		dest = name + o.suffix
		write = func(w io.Writer) error { return o.deflate(w, in, fi, &st) }
	} else {
		if !pipe && !known {
			if !o.quiet {
				o.warn("%s: unknown suffix -- ignored", name)
			}
			return
		}
		src := &countReader{Reader: in}
		r := bufio.NewReader(src)
		magic, _ := r.Peek(2)
		if string(magic) != "\x1f\x8b" && o.force && pipe && !o.test && !o.list {
			if _, err := io.Copy(os.Stdout, r); err != nil {
				o.fail(name, err)
			}
			return
		}
		if len(magic) == 2 && string(magic) != "\x1f\x8b" {
			o.bad(name, gzip.ErrHeader)
			return
		}
		member := &gzMember{Reader: r}
		gz, err := gzip.NewReader(member)
		if err != nil {
			o.bad(name, err)
			return
		}
		defer gz.Close()
		st.overhead = src.n - int64(r.Buffered()) + 8
		if o.restore {
			if !gz.ModTime.IsZero() {
				st.stamp = gz.ModTime
			}
			if base := originalName(gz.Name); base != "" {
				dest = name[:len(name)-len(filepath.Base(name))] + base
			}
		}
		write = func(w io.Writer) error { return o.inflate(name, w, src, member, gz, &st) }
	}
	o.output(in, fi, name, dest, &st, write)
}

func (o *gzOptions) output(in *os.File, fi os.FileInfo, name, dest string, st *gzStats, write func(io.Writer) error) {
	pipe := o.stdout || fi == nil
	if !pipe {
		if target, err := os.Stat(NativePath(dest)); err == nil && os.SameFile(fi, target) {
			o.warn("%s and %s are the same file -- unchanged", name, dest)
			return
		}
	}
	if !pipe && !o.force {
		if _, err := os.Lstat(NativePath(dest)); err == nil && !confirmGzip(dest) {
			if o.status == 0 {
				o.status = 2
			}
			return
		}
	}
	var err error
	switch {
	case o.test || o.list:
		err = write(io.Discard)
	case pipe:
		dest = "stdout"
		err = write(os.Stdout)
	default:
		err = replaceFile(dest, fi.Mode(), st.stamp, write)
	}
	if err != nil {
		if o.decompress {
			o.bad(name, err)
		} else {
			o.fail(name, err)
		}
		return
	}
	if !pipe && !o.keep {
		in.Close()
		if err = os.Remove(NativePath(name)); err != nil {
			o.fail(name, err)
		}
	}
	if o.list {
		if !st.trailing {
			o.printList(dest, *st)
		}
	} else if o.verbose {
		o.printVerbose(name, dest, fi, *st)
	}
}

// gzip's name field holds bytes. Go exposes them as Latin-1 code points.
func originalName(s string) string {
	b := make([]byte, 0, len(s))
	for _, c := range s {
		b = append(b, byte(c))
	}
	base := filepath.Base(strings.ReplaceAll(string(b), "\\", "/"))
	if base == "." || !filepath.IsLocal(base) || strings.Contains(base, ":") {
		return ""
	}
	return base
}

func confirmGzip(dest string) bool {
	fmt.Fprintf(os.Stderr, "gzip: %s already exists;", dest)
	if terminal(os.Stdin) {
		fmt.Fprint(os.Stderr, " do you wish to overwrite (y or n)? ")
		answer, _ := bufio.NewReader(os.Stdin).ReadString('\n')
		if strings.HasPrefix(strings.ToLower(answer), "y") {
			return true
		}
	}
	fmt.Fprintln(os.Stderr, "\tnot overwritten")
	return false
}

type countReader struct {
	io.Reader
	n int64
}

func (c *countReader) Read(b []byte) (int, error) {
	n, err := c.Reader.Read(b)
	c.n += int64(n)
	return n, err
}

type countWriter struct {
	io.Writer
	n int64
}

func (c *countWriter) Write(b []byte) (int, error) {
	n, err := c.Writer.Write(b)
	c.n += int64(n)
	return n, err
}

func (o *gzOptions) deflate(w io.Writer, in io.Reader, fi os.FileInfo, st *gzStats) error {
	dst := &countWriter{Writer: w}
	gz, err := gzip.NewWriterLevel(dst, o.level)
	if err != nil {
		return err
	}
	gz.OS = 3
	st.overhead = 18
	if fi != nil && o.save {
		gz.ModTime = st.stamp
		for _, c := range []byte(fi.Name()) {
			gz.Name += string(rune(c))
		}
		st.overhead += int64(len(fi.Name()) + 1)
	}
	st.plain, err = io.Copy(gz, in)
	if err != nil {
		return err
	}
	err = gz.Close()
	st.packed = dst.n
	return err
}

// gzip.ErrChecksum covers two independent checks. Keep the trailer so the
// diagnostic can distinguish corrupt sizes from corrupt data.
type gzMember struct {
	*bufio.Reader
	trailer [8]byte
}

func (m *gzMember) Read(b []byte) (int, error) {
	n, err := m.Reader.Read(b)
	k := min(n, len(m.trailer))
	copy(m.trailer[:], m.trailer[k:])
	copy(m.trailer[8-k:], b[n-k:n])
	return n, err
}

var errLength = errors.New("incorrect gzip length")

func (o *gzOptions) inflate(name string, w io.Writer, src *countReader, r *gzMember, gz *gzip.Reader, st *gzStats) error {
	// Stop at each trailer so padding is distinct from a truncated member.
	for {
		gz.Multistream(false)
		hash := crc32.NewIEEE()
		out := w
		if o.list && o.verbose {
			out = hash
		}
		n, err := io.Copy(out, gz)
		if err == gzip.ErrChecksum && binary.LittleEndian.Uint32(r.trailer[4:]) != uint32(n) {
			return errLength
		}
		if err != nil {
			return err
		}
		st.plain = n
		st.crc = hash.Sum32()
		st.packed = src.n - int64(r.Buffered())
		b, err := r.Peek(1)
		if err == io.EOF {
			return nil
		}
		if err != nil {
			return err
		}
		if b[0] == 0 {
			st.trailing = true
			for {
				c, err := r.ReadByte()
				if err == io.EOF {
					if o.verbose {
						o.trailing(name, "zero bytes", st)
					}
					return nil
				}
				if err != nil {
					return err
				}
				if c != 0 {
					break
				}
			}
		} else if magic, _ := r.Peek(2); string(magic) == "\x1f\x8b" {
			if err := gz.Reset(r); err != nil {
				return err
			}
			st.overhead = 0
			continue
		} else if len(magic) < 2 {
			return io.ErrUnexpectedEOF
		}
		o.trailing(name, "garbage", st)
		return nil
	}
}

func (o *gzOptions) trailing(name, kind string, st *gzStats) {
	st.trailing = true
	st.overhead = 0
	if o.verbose && !o.list && name != "stdin" {
		fmt.Fprintf(os.Stderr, "%s:\t", name)
	}
	if !o.quiet {
		fmt.Fprintln(os.Stderr)
	}
	o.warn("%s: decompression OK, trailing %s ignored", name, kind)
}

func (o *gzOptions) bad(name string, err error) {
	var text string
	switch err {
	case io.EOF, io.ErrUnexpectedEOF:
		text = "unexpected end of file"
	case gzip.ErrHeader:
		text = "not in gzip format"
	case errLength:
		text = "invalid compressed data--length error"
	case gzip.ErrChecksum:
		text = "invalid compressed data--crc error"
	default:
		var pe *os.PathError
		if errors.As(err, &pe) {
			o.fail(name, err)
			return
		}
		text = "invalid compressed data--format violated"
	}
	fmt.Fprintf(os.Stderr, "\ngzip: %s: %s\n", name, text)
	o.status = 1
}

func (s gzStats) ratio() float64 {
	if s.plain == 0 {
		return 0
	}
	return float64(s.plain-s.packed+s.overhead) * 100 / float64(s.plain)
}

func (s gzStats) row(name string, verbose bool) {
	if verbose {
		if name == "(totals)" {
			fmt.Print(strings.Repeat(" ", 28))
		} else {
			fmt.Printf("defla %08x %s ", s.crc, s.stamp.Local().Format("Jan _2 15:04"))
		}
	}
	fmt.Printf("%19d %19d %5.1f%% %s\n", s.packed, s.plain, s.ratio(), name)
}

func (o *gzOptions) printList(name string, s gzStats) {
	if o.listed == 0 && !o.quiet {
		if o.verbose {
			fmt.Print("method  crc     date  time  ")
		}
		fmt.Println("         compressed        uncompressed  ratio uncompressed_name")
	}
	s.row(name, o.verbose)
	o.listed++
	o.totals.packed += s.packed
	o.totals.plain += s.plain
	o.totals.overhead = s.overhead
}

func (o *gzOptions) printVerbose(name, dest string, fi os.FileInfo, s gzStats) {
	if fi != nil && !s.trailing {
		fmt.Fprintf(os.Stderr, "%s:\t", name)
	}
	if o.test {
		fmt.Fprintln(os.Stderr, " OK")
		return
	}
	if fi == nil && o.decompress {
		return
	}
	fmt.Fprintf(os.Stderr, "%5.1f%%", s.ratio())
	if fi != nil {
		verb := "replaced with"
		if o.keep {
			verb = "created"
		}
		fmt.Fprintf(os.Stderr, " -- %s %s", verb, dest)
	}
	fmt.Fprintln(os.Stderr)
}

const gzipUsage = `Usage: gzip [OPTION]... [FILE]...
  -c, --stdout       write to standard output
  -d, --decompress   decompress
  -k, --keep         keep input files
  -f, --force        overwrite output files
  -n, -N             omit or restore name and time
  -q, -v             quiet or verbose
  -r, --recursive    descend into folders
  -l, --list         list sizes
  -t, --test         check integrity
  -S, --suffix SUF   use SUF instead of .gz
  -1 .. -9           --fast to --best
With no FILE, or when FILE is -, read standard input.`
