// SPDX-License-Identifier: Apache-2.0

package main

import (
	"archive/zip"
	"bufio"
	"compress/bzip2"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"
	"time"
)

type unzipOptions struct {
	patterns
	archive, dir                                                   string
	overwrite, never, junk, pipe, test, list, verbose, info, names bool
	quiet, status                                                  int
	answers                                                        *bufio.Reader
	root                                                           *os.Root
	dirs                                                           []dirStamp
}

type dirStamp struct {
	name  string
	stamp time.Time
}

func (o *unzipOptions) parse(args []string) bool {
	exclude := false
	for len(args) > 0 {
		a := args[0]
		args = args[1:]
		if a == "-x" {
			exclude = true
			continue
		}
		if o.archive != "" && !strings.HasPrefix(a, "-d") || !strings.HasPrefix(a, "-") {
			switch {
			case o.archive == "":
				o.archive = a
			case exclude:
				o.exclude = append(o.exclude, a)
			default:
				o.include = append(o.include, a)
			}
			continue
		}
		if a == "-" {
			return false
		}
		if !o.switches(a, &args, &exclude) {
			return false
		}

	}
	return o.archive != ""
}

func (o *unzipOptions) switches(a string, args *[]string, exclude *bool) bool {
	if strings.HasPrefix(a, "--") {
		o.negated(a[2:])
		return false
	}
	for i := 1; i < len(a); i++ {
		switch a[i] {
		case 'o':
			o.overwrite = true
		case 'n':
			o.never = true
		case 'q':
			o.quiet++
		case 'j':
			o.junk = true
		case 'C':
			o.fold = true
		case 'a':
		case 'p':
			o.pipe = true
			o.quiet = 3
		case 'l':
			o.list = true
		case 'v':
			o.list = true
			o.verbose = true
		case 'Z':
			o.info = true
			o.list = true
		case '1':
			if !o.info {
				return false
			}
			o.names = true
			o.list = true
		case 't':
			o.test = true
		case 'd':
			if i+1 < len(a) {
				o.dir = a[i+1:]
				i = len(a)
			} else if len(*args) > 0 {
				o.dir, *args = (*args)[0], (*args)[1:]
			} else {
				return false
			}
			*exclude = false
		default:
			return false
		}
	}
	return true
}

func (o *unzipOptions) negated(flags string) {
	// A second dash negates the next recognized modifier, not a long option.
	negate := true
	for _, c := range flags {
		switch c {
		case 'o':
			o.overwrite = !negate
		case 'n':
			o.never = !negate
		case 'a', 'C', 'f', 'j', 'l', 'p', 'q', 't', 'u', 'v', 'x':
		default:
			continue
		}
		negate = false
	}
}

func runUnzip(args []string) int {
	o := unzipOptions{answers: bufio.NewReader(os.Stdin)}
	o.matched = make(map[string]bool)
	valid := o.parse(args)
	if o.overwrite && o.never {
		fmt.Fprintln(os.Stderr, "caution:  both -n and -o specified; ignoring -o")
	}
	if !valid {
		if len(args) > 0 && args[len(args)-1] == "-d" {
			fmt.Fprintln(os.Stderr, "error:  must specify directory to which to extract with -d option")
			return 10
		}
		w := os.Stderr
		status := 10
		if len(args) == 0 || o.verbose && o.archive == "" {
			w = os.Stdout
			status = 0
		}
		fmt.Fprint(w, unzipUsage)
		return status
	}
	if o.info && len(o.include)+len(o.exclude) > 0 {
		o.quiet = 2
	}
	return o.open()
}

func (o *unzipOptions) open() int {
	var z *zip.ReadCloser
	var err error
	for _, name := range []string{o.archive, o.archive + ".zip", o.archive + ".ZIP"} {
		z, err = zip.OpenReader(NativePath(name))
		if !os.IsNotExist(err) {
			o.archive = name
			break
		}
	}
	if os.IsNotExist(err) {
		cmd := "unzip"
		if o.info {
			cmd = "zipinfo"
		}
		if o.quiet < 3 {
			fmt.Fprintf(o.diagnostics(), "%s:  cannot find or open %s, %s.zip or %s.ZIP.\n", cmd, o.archive, o.archive, o.archive)
		}
		return 9
	}
	if o.quiet == 0 && !o.names {
		fmt.Printf("Archive:  %s\n", o.archive)
	}
	if err != nil && !errors.Is(err, zip.ErrInsecurePath) {
		fmt.Fprintf(os.Stderr, "unzip:  cannot find zipfile directory in %s\n", o.archive)
		return 9
	}
	defer z.Close()
	z.RegisterDecompressor(12, func(r io.Reader) io.ReadCloser { return io.NopCloser(bzip2.NewReader(r)) })
	if len(z.File) == 0 {
		if o.info {
			fmt.Println("Empty zipfile.")
		} else {
			fmt.Fprintf(o.diagnostics(), "warning [%s]:  zipfile is empty\n", o.archive)
		}
		return 1
	}
	if o.list {
		return o.listFiles(z)
	}
	if !o.pipe && !o.test {
		if status := o.openTarget(); status != 0 {
			return status
		}
		defer o.root.Close()
	}
	return o.process(z)
}

func (o *unzipOptions) openTarget() int {
	dir := "."
	if o.dir != "" {
		dir = NativePath(o.dir)
	}
	var err error
	o.root, err = targetRoot(dir)
	if err == nil {
		return 0
	}
	fmt.Fprintf(os.Stderr, "checkdir: cannot create extraction directory: %s\n", o.dir)
	return 2
}

// The way to the folder is the person's own and may lead through links. Below it, nothing in the archive can leave: os.Root sees to that.
func targetRoot(dir string) (*os.Root, error) {
	if err := os.MkdirAll(dir, 0755); err != nil {
		return nil, err
	}
	return os.OpenRoot(dir)
}

func (o *unzipOptions) process(z *zip.ReadCloser) int {
	var err error
	count := 0
	for _, f := range z.File {
		name := memberName(f)
		if !o.selected(name) {
			continue
		}
		count++
		switch {
		case o.test:
			if o.quiet == 0 {
				fmt.Printf("    testing: %-22s   ", name)
			}
			err = copyMember(io.Discard, f)
			if err == nil && o.quiet == 0 {
				fmt.Println("OK")
			}
		case o.pipe:
			err = copyMember(os.Stdout, f)
		default:
			err = o.extract(f, name)
		}
		if err != nil {
			fmt.Fprintf(o.diagnostics(), "error: %s: %s\n", name, err)
			o.status = 2
		}
	}
	for i := len(o.dirs) - 1; i >= 0; i-- {
		o.restoreDir(o.dirs[i])
	}
	o.unmatched()
	if o.test && o.quiet < 2 {
		o.testSummary(count)
	}
	if count == 0 && o.status == 0 {
		return 11
	}
	return o.status
}

func copyMember(w io.Writer, f *zip.File) error {
	r, err := f.Open()
	if err != nil {
		return err
	}
	defer r.Close()
	_, err = io.Copy(w, r)
	return err
}

func (o *unzipOptions) diagnostics() io.Writer {
	if o.test {
		return os.Stdout
	}
	return os.Stderr
}

func (o *unzipOptions) unmatched() {
	for _, p := range o.include {
		if !o.matched[p] {
			fmt.Fprintf(o.diagnostics(), "caution: filename not matched:  %s\n", p)
			if !o.info && o.status == 0 {
				o.status = 11
			}
		}
	}
	for _, p := range o.exclude {
		if !o.matched[p] {
			fmt.Fprintf(o.diagnostics(), "caution: excluded filename not matched:  %s\n", p)
		}
	}
}

func plural(n int) string {
	if n == 1 {
		return "file"
	}
	return "files"
}

func (o *unzipOptions) testSummary(n int) {
	switch {
	case o.status != 0:
		fmt.Printf("At least one error was detected in %s.\n", o.archive)
	case n == 0:
		fmt.Printf("Caution:  zero files tested in %s.\n", o.archive)
	case len(o.include)+len(o.exclude) > 0:
		fmt.Printf("No errors detected in %s for the %d %s tested.\n", o.archive, n, plural(n))
	default:
		fmt.Printf("No errors detected in compressed data of %s.\n", o.archive)
	}
}

func (o *unzipOptions) listFiles(z *zip.ReadCloser) int {
	if !o.names && o.quiet < 2 {
		switch {
		case o.info:
			fi, err := os.Stat(NativePath(o.archive))
			if err == nil {
				fmt.Printf("Zip file size: %d bytes, number of entries: %d\n", fi.Size(), len(z.File))
			}
		case o.verbose:
			fmt.Println(" Length   Method    Size  Cmpr    Date    Time   CRC-32   Name\n--------  ------  ------- ---- ---------- ----- --------  ----")
		default:
			fmt.Println("  Length      Date    Time    Name\n---------  ---------- -----   ----")
		}
	}
	var size, packed uint64
	n := 0
	for _, f := range z.File {
		name := memberName(f)
		if !o.selected(name) {
			continue
		}
		n++
		size += f.UncompressedSize64
		packed += f.CompressedSize64
		stamp := f.Modified.Local().Format("2006-01-02 15:04")
		switch {
		case o.names:
			fmt.Println(name)
		case o.info:
			printInfo(f, name)
		case o.verbose:
			fmt.Printf("%8d  %-6s  %7d %3d%% %s %08x  %s\n", f.UncompressedSize64, zipMethod(f), f.CompressedSize64, listPercent(f.UncompressedSize64, f.CompressedSize64), stamp, f.CRC32, name)
		default:
			fmt.Printf("%9d  %s   %s\n", f.UncompressedSize64, stamp, name)
		}
	}
	if !o.names && o.quiet < 2 {
		switch {
		case o.info:
			ratio := 0.0
			if size != 0 {
				ratio = 100 - 100*float64(packed)/float64(size)
			}
			fmt.Printf("%d %s, %d bytes uncompressed, %d bytes compressed:  %.1f%%\n", n, plural(n), size, packed, ratio)
		case o.verbose:
			fmt.Printf("--------          -------  ---                            -------\n%8d          %7d %3d%%                            %d %s\n", size, packed, listPercent(size, packed), n, plural(n))
		default:
			fmt.Printf("---------                     -------\n%9d                     %d %s\n", size, n, plural(n))
		}
	}
	if o.info {
		o.unmatched()
	}
	if n == 0 {
		return 11
	}
	return 0
}

func zipMethod(f *zip.File) string {
	switch f.Method {
	case zip.Store:
		return "Stored"
	case zip.Deflate:
		return "Defl:" + string("NXFS"[(f.Flags>>1)&3])
	case 12:
		return "BZip2"
	}
	return "Unkwn"
}

func printInfo(f *zip.File, name string) {
	method := "stor"
	if f.Method == zip.Deflate {
		method = "def" + zipMethod(f)[5:]
	}
	extra := "-"
	if len(f.Extra) > 0 {
		extra = "x"
	}
	system := "unx"
	if f.CreatorVersion>>8 == 0 {
		system = "fat"
	}
	fmt.Printf("%s %4.1f %s %8d b%s %s %s %s\n", f.Mode(), float64(f.CreatorVersion&255)/10, system, f.UncompressedSize64, extra, method, f.Modified.Local().Format("06-Jan-02 15:04"), name)
}

func safeMember(name string) bool {
	if name == "" || strings.HasPrefix(name, "/") || strings.ContainsAny(name, ":\\\x00") {
		return false
	}
	for _, part := range strings.Split(name, "/") {
		if part == ".." || strings.TrimRight(part, " ") == ".." {
			return false
		}
	}
	return filepath.IsLocal(filepath.FromSlash(name)) && path.Clean(name) != "."
}

func (o *unzipOptions) unsafe(name string) {
	fmt.Fprintf(os.Stderr, "warning: skipped unsafe path: %s\n", name)
	o.status = max(o.status, 1)
}

var errUnsafe = errors.New("unsafe extraction path")

// os.Root confines races. Lstat also rejects links that point back inside it.
func (o *unzipOptions) mkdirs(dir string) (bool, error) {
	if dir == "." {
		return false, nil
	}
	prefix := ""
	created := false
	for _, part := range strings.Split(dir, "/") {
		prefix = path.Join(prefix, part)
		fi, err := o.root.Lstat(prefix)
		if os.IsNotExist(err) {
			if err = o.root.Mkdir(prefix, 0755); err != nil {
				return false, err
			}
			created = true
			continue
		}
		if err != nil {
			return false, err
		}
		if !fi.IsDir() || fi.Mode()&os.ModeSymlink != 0 {
			return false, errUnsafe
		}
	}
	return created, nil
}

func (o *unzipOptions) extract(f *zip.File, name string) error {
	if !safeMember(name) {
		o.unsafe(name)
		return nil
	}
	isDir := f.Mode().IsDir()
	name = path.Clean(name)
	if o.junk {
		if isDir {
			return nil
		}
		name = path.Base(name)
	}
	display := name
	if o.dir != "" {
		display = strings.TrimSuffix(o.dir, "/") + "/" + name
	}
	dir := path.Dir(name)
	if isDir {
		dir = name
	}
	made, err := o.mkdirs(dir)
	if err == errUnsafe {
		o.unsafe(name)
		return nil
	}
	if err != nil {
		return err
	}
	if isDir {
		if made && o.quiet == 0 {
			fmt.Printf("   creating: %s/\n", display)
		}
		o.dirs = append(o.dirs, dirStamp{name, f.Modified})
		return nil
	}
	var target string
	if f.Mode()&os.ModeSymlink != 0 {
		if f.UncompressedSize64 > 4096 {
			o.unsafe(name)
			return nil
		}
		var text strings.Builder
		if err := copyMember(&text, f); err != nil {
			return err
		}
		target = text.String()
		if !safeMember(target) {
			o.unsafe(name)
			return nil
		}
	}
	return o.extractFile(f, name, display, target)
}

func (o *unzipOptions) extractFile(f *zip.File, name, display, target string) error {
	if fi, err := o.root.Lstat(name); err == nil {
		if !fi.Mode().IsRegular() {
			o.unsafe(name)
			return nil
		}
		if o.never || !o.overwrite && !o.confirm(display) {
			return nil
		}
		// Unlink first: even a regular file may be a hard link outside the root.
		if err = o.root.Remove(name); err != nil {
			return err
		}
	} else if !os.IsNotExist(err) {
		return err
	}
	if target != "" {
		if makeLink(o.root, name, target) == nil {
			return nil
		}
		return o.writeMember(name, f, func(w io.Writer) error { _, err := io.WriteString(w, target); return err })
	}
	if o.quiet == 0 {
		action := "  inflating"
		if f.Method == zip.Store {
			action = " extracting"
		}
		fmt.Printf("%s: %-22s  \n", action, display)
	}
	return o.writeMember(name, f, func(w io.Writer) error { return copyMember(w, f) })
}

func (o *unzipOptions) confirm(display string) bool {
	fmt.Fprintf(os.Stderr, "replace %s? [y]es, [n]o, [A]ll, [N]one, [r]ename: ", display)
	s, err := o.answers.ReadString('\n')
	if err != nil && s == "" {
		fmt.Fprintln(os.Stderr, " NULL\n(EOF or read error, treating as \"[N]one\" ...)")
		o.never = true
		o.status = max(o.status, 1)
		return false
	}
	switch strings.TrimSpace(s) {
	case "A":
		o.overwrite = true
		return true
	case "y", "Y":
		return true
	case "N":
		o.never = true
	}
	return false
}

func (o *unzipOptions) writeMember(name string, f *zip.File, write func(io.Writer) error) error {
	mode := f.Mode().Perm() & 0755
	if mode == 0 || f.Mode()&os.ModeSymlink != 0 {
		mode = 0644
	}
	out, err := o.root.OpenFile(name, os.O_CREATE|os.O_EXCL|os.O_WRONLY, mode)
	if err != nil {
		return err
	}
	err = write(out)
	if err == nil {
		err = setTime(out, f.Modified)
	}
	if e := out.Close(); err == nil {
		err = e
	}
	if err != nil {
		o.root.Remove(name)
	}
	return err
}

func (o *unzipOptions) restoreDir(d dirStamp) {
	if f, err := o.root.Open(d.name); err == nil {
		defer f.Close()
		setTime(f, d.stamp)
	}
}

// Info-ZIP rounds the ratio to tenths before printing whole percentages.
func listPercent(size, packed uint64) int {
	if size == 0 {
		return 0
	}
	tenths := int(1000.5 - 1000*float64(packed)/float64(size))
	return (tenths + 5) / 10
}

// Scripts can distinguish an invalid switch by the reference usage diagnostic.
const unzipUsage = "UnZip 6.00 of 20 April 2009, by Debian. Original by Info-ZIP.\n" +
	"\n" +
	"Usage: unzip [-Z] [-opts[modifiers]] file[.zip] [list] [-x xlist] [-d exdir]\n" +
	"  Default action is to extract files in list, except those in xlist, to exdir;\n" +
	"  file[.zip] may be a wildcard.  -Z => ZipInfo mode (\"unzip -Z\" for usage).\n" +
	"\n" +
	"  -p  extract files to pipe, no messages     -l  list files (short format)\n" +
	"  -f  freshen existing files, create none    -t  test compressed archive data\n" +
	"  -u  update files, create if necessary      -z  display archive comment only\n" +
	"  -v  list verbosely/show version info       -T  timestamp archive to latest\n" +
	"  -x  exclude files that follow (in xlist)   -d  extract files into exdir\n" +
	"modifiers:\n" +
	"  -n  never overwrite existing files         -q  quiet mode (-qq => quieter)\n" +
	"  -o  overwrite files WITHOUT prompting      -a  auto-convert any text files\n" +
	"  -j  junk paths (do not make directories)   -aa treat ALL files as text\n" +
	"  -U  use escapes for all non-ASCII Unicode  -UU ignore any Unicode fields\n" +
	"  -C  match filenames case-insensitively     -L  make (some) names lowercase\n" +
	"  -X  restore UID/GID info                   -V  retain VMS version numbers\n" +
	"  -K  keep setuid/setgid/tacky permissions   -M  pipe through \"more\" pager\n" +
	"  -O CHARSET  specify a character encoding for DOS, Windows and OS/2 archives\n" +
	"  -I CHARSET  specify a character encoding for UNIX and other archives\n" +
	"\n" +
	"See \"unzip -hh\" or unzip.txt for more help.  Examples:\n" +
	"  unzip data1 -x joe   => extract all files except joe from zipfile data1.zip\n" +
	"  unzip -p foo | more  => send contents of foo.zip via pipe into program more\n" +
	"  unzip -fo foo ReadMe => quietly replace existing ReadMe if archive file newer\n"
