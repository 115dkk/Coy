// SPDX-License-Identifier: Apache-2.0

package main

import (
	"bufio"
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"os"
	"strings"
	"time"
	"unicode"
	"unicode/utf16"
	"unicode/utf8"

	"golang.org/x/text/encoding"
	"golang.org/x/text/encoding/charmap"
	"golang.org/x/text/encoding/htmlindex"
	"golang.org/x/text/encoding/ianaindex"
	"golang.org/x/text/encoding/japanese"
	"golang.org/x/text/encoding/korean"
	"golang.org/x/text/encoding/simplifiedchinese"
	"golang.org/x/text/encoding/traditionalchinese"
	uni "golang.org/x/text/encoding/unicode"
	"golang.org/x/text/encoding/unicode/utf32"
	"golang.org/x/text/transform"
	"golang.org/x/text/unicode/norm"
)

const charsetList = `ASCII US-ASCII UTF-8 UTF-16 UTF-16LE UTF-16BE UTF-32 UTF-32LE UTF-32BE UCS-2 UCS-2LE UCS-2BE
EUC-KR CP949 UHC MS949 SHIFT_JIS CP932 EUC-JP ISO-2022-JP GBK GB18030 CP936 BIG5
 LATIN1 ISO-8859-1 CP1252 KOI8-R`

var separators = strings.NewReplacer("-", "", "_", "")

func key(s string) string { return strings.ToLower(separators.Replace(s)) }

func charset(name string) encoding.Encoding {
	switch key(name) {
	case "", "utf8":
		return uni.UTF8
	case "utf16":
		return uni.UTF16(uni.LittleEndian, uni.UseBOM)
	case "utf16le", "ucs2", "ucs2le":
		return uni.UTF16(uni.LittleEndian, uni.IgnoreBOM)
	case "utf16be", "ucs2be":
		return uni.UTF16(uni.BigEndian, uni.IgnoreBOM)
	case "utf32":
		return utf32.UTF32(utf32.LittleEndian, utf32.UseBOM)
	case "utf32le":
		return utf32.UTF32(utf32.LittleEndian, utf32.IgnoreBOM)
	case "utf32be":
		return utf32.UTF32(utf32.BigEndian, utf32.IgnoreBOM)
	case "ascii", "usascii", "ansix3.41968":
		e, _ := ianaindex.IANA.Encoding("US-ASCII")
		return e
	case "latin1", "iso88591":
		return charmap.ISO8859_1
	case "cp949", "uhc", "ms949", "euckr", "windows949":
		return korean.EUCKR
	case "cp932", "shiftjis", "sjis", "mskanji", "windows31j":
		return japanese.ShiftJIS
	case "eucjp":
		return japanese.EUCJP
	case "iso2022jp":
		return japanese.ISO2022JP
	case "gbk", "cp936":
		return simplifiedchinese.GBK
	case "gb18030":
		return simplifiedchinese.GB18030
	case "big5", "cp950":
		return traditionalchinese.Big5
	case "koi8r":
		return charmap.KOI8R
	}
	for _, s := range []string{name, strings.ReplaceAll(name, "_", "-"), key(name)} {
		if e, _ := ianaindex.IANA.Encoding(s); e != nil {
			return e
		}
		if e, err := htmlindex.Get(s); err == nil && e != encoding.Replacement {
			return e
		}
	}
	return nil
}

type converter struct {
	from, to               string
	drop, ignore, translit bool
	src, dst               encoding.Encoding
}

const iconvHint = "Try `iconv --help' or `iconv --usage' for more information."

func runIconv(args []string) int {
	c := converter{from: "UTF-8", to: "UTF-8"}
	output := "-"
	list := false
	long := map[string]byte{"from-code": 'f', "to-code": 't', "output": 'o', "list": 'l', "silent": 's', "verbose": 'v'}
	files, problem := parseOptions(args, "csl", "fto", long, func(flag byte, v string) {
		switch flag {
		case 'f':
			c.from = v
		case 't':
			c.to = v
		case 'c':
			c.drop = true
		case 'o':
			output = v
		case 'l':
			list = true
		}
	})
	if problem != "" {
		fmt.Fprintf(os.Stderr, "iconv: %s\n%s\n", problem, iconvHint)
		return 64
	}
	if list {
		for _, s := range strings.Fields(charsetList) {
			fmt.Println(s + "//")
		}
		for _, e := range charmap.All {
			if s, err := ianaindex.IANA.Name(e); err == nil {
				fmt.Println(s + "//")
			}
		}
		return 0
	}
	var suffix string
	c.to, suffix, _ = strings.Cut(c.to, "//")
	c.from, _, _ = strings.Cut(c.from, "//")
	for _, s := range strings.FieldsFunc(strings.ToUpper(suffix), func(r rune) bool { return r == '/' || r == ',' }) {
		switch s {
		case "IGNORE":
			c.ignore = true
		case "TRANSLIT":
			c.translit = true
		}
	}
	c.src, c.dst = charset(c.from), charset(c.to)
	if c.src == nil || c.dst == nil {
		switch {
		case c.src == nil && c.dst == nil:
			fmt.Fprintf(os.Stderr, "iconv: conversions from `%s' and to `%s' are not supported\n", c.from, c.to)
		case c.src == nil:
			fmt.Fprintf(os.Stderr, "iconv: conversion from `%s' is not supported\n", c.from)
		default:
			fmt.Fprintf(os.Stderr, "iconv: conversion to `%s' is not supported\n", c.to)
		}
		fmt.Fprintln(os.Stderr, iconvHint)
		return 1
	}
	return c.output(output, files)
}

func (c converter) output(output string, files []string) int {
	if stdoutName(output) {
		return c.files(os.Stdout, files)
	}
	out := &conversionFile{name: NativePath(output)}
	defer out.close()
	if fi, err := os.Stat(out.name); err == nil && fi.Mode().IsRegular() {
		for _, name := range files {
			if stdinName(name) {
				continue
			}
			if input, err := os.Stat(NativePath(name)); err == nil && os.SameFile(fi, input) {
				return c.inPlace(output, fi.Mode(), files)
			}
		}
	}
	return c.files(out, files)
}

func (c converter) inPlace(output string, mode os.FileMode, files []string) int {
	err := replaceFile(output, mode, time.Time{}, func(w io.Writer) error {
		if c.files(w, files) != 0 {
			return errConversion
		}
		return nil
	})
	if err == nil {
		return 0
	}
	if err != errConversion {
		fmt.Fprintln(os.Stderr, "iconv: cannot open output file:", message(err))
	}
	return 1
}

var errConversion = errors.New("conversion failed")

// glibc does not create -o until the first converted byte is ready.
type conversionFile struct {
	name string
	f    *os.File
}

func (out *conversionFile) Write(b []byte) (int, error) {
	if out.f == nil {
		f, err := os.Create(out.name)
		if err != nil {
			return 0, fmt.Errorf("cannot open output file: %s", message(err))
		}
		out.f = f
	}
	return out.f.Write(b)
}

func (out *conversionFile) close() {
	if out.f != nil {
		out.f.Close()
	}
}

func (c converter) files(out io.Writer, files []string) int {
	status := 0
	for _, name := range operands(files) {
		f, err := input(name)
		if err != nil {
			fmt.Fprintf(os.Stderr, "iconv: cannot open input file `%s': %s\n", name, message(err))
			status = 1
			continue
		}
		w := bufio.NewWriterSize(out, 32768)
		err = c.convert(w, f)
		closeInput(f)
		if e := w.Flush(); err == nil {
			err = e
		}
		if err != nil {
			fmt.Fprintln(os.Stderr, "iconv:", err)
			return 1
		}
	}
	return status
}

func illegal(pos int64) error { return fmt.Errorf("illegal input sequence at position %d", pos) }

func incomplete() error { return fmt.Errorf("incomplete character or shift sequence at end of buffer") }

// Decoders normally replace bad input. Limit each step to one source character
// so an error can still point to its first byte, even after a wide character.
func decodeOne(d *encoding.Decoder, dst, src []byte) (int, int, error) {
	for size := 1; size <= len(src); size++ {
		n, m, err := d.Transform(dst, src[:size], false)
		if n != 0 || m != 0 || err != transform.ErrShortSrc {
			return n, m, err
		}
	}
	return 0, 0, transform.ErrShortSrc
}

type sourceDecoder struct {
	name                   string
	decoder                *encoding.Decoder
	order                  binary.ByteOrder
	ascii, wide, ucs, utf8 bool
	buffer                 [16]byte
}

func (c converter) decoder() *sourceDecoder {
	name := key(c.from)
	d := &sourceDecoder{name: name, decoder: c.src.NewDecoder(), order: binary.LittleEndian, utf8: c.src == uni.UTF8}
	if strings.HasSuffix(name, "be") {
		d.order = binary.BigEndian
	}
	d.ucs = strings.HasPrefix(name, "ucs2")
	d.wide = strings.HasPrefix(name, "utf16") || d.ucs
	// Some IANA encodings, including EBCDIC, do not preserve ASCII bytes.
	d.ascii = d.utf8 || c.src == korean.EUCKR || c.src == japanese.ShiftJIS || c.src == japanese.EUCJP || c.src == simplifiedchinese.GBK || c.src == simplifiedchinese.GB18030 || c.src == traditionalchinese.Big5
	if table, ok := c.src.(*charmap.Charmap); ok {
		d.ascii = true
		for i := 0; i < 128; i++ {
			if table.DecodeByte(byte(i)) != rune(i) {
				d.ascii = false
				break
			}
		}
	}
	return d
}

// A zero byte count asks for more input. A nil chunk with a positive count
// denotes a malformed sequence, not a literal replacement character.
func (d *sourceDecoder) next(data []byte, pos int64) ([]byte, int) {
	if d.ascii && data[0] < 128 {
		n := 1
		for n < len(data) && data[n] < 128 {
			n++
		}
		return data[:n], n
	}
	if d.wide {
		return d.nextWide(data, pos)
	}
	if d.utf8 {
		if !utf8.FullRune(data) {
			return nil, 0
		}
		ch, n := utf8.DecodeRune(data)
		if ch == utf8.RuneError && n == 1 {
			return nil, n
		}
		return data[:n], n
	}
	count, size, err := decodeOne(d.decoder, d.buffer[:], data)
	if err == transform.ErrShortSrc {
		return nil, 0
	}
	chunk := d.buffer[:count]
	if err != nil || size == 0 {
		return nil, 1
	}
	if bytes.Contains(chunk, []byte("\ufffd")) && !validReplacement(d.name, data[:size]) {
		return nil, size
	}
	return chunk, size
}

func (d *sourceDecoder) nextWide(data []byte, pos int64) ([]byte, int) {
	if len(data) < 2 {
		return nil, 0
	}
	if pos == 0 && d.name == "utf16" {
		if data[0] == 0xfe && data[1] == 0xff {
			d.order = binary.BigEndian
		}
		if d.order.Uint16(data) == 0xfeff {
			return data[:0], 2
		}
	}
	ch := rune(d.order.Uint16(data))
	size := 2
	if utf16.IsSurrogate(ch) {
		if d.ucs || ch >= 0xdc00 {
			return nil, 2
		}
		if len(data) < 4 {
			return nil, 0
		}
		ch = utf16.DecodeRune(ch, rune(d.order.Uint16(data[2:])))
		if ch == utf8.RuneError {
			return nil, 2
		}
		size = 4
	}
	return d.buffer[:utf8.EncodeRune(d.buffer[:], ch)], size
}

type destination struct {
	encoder              *encoding.Encoder
	w                    io.Writer
	buffer               []byte
	ucs, translit, wrote bool
}

func (d *destination) put(chunk []byte) (bool, error) {
	if chunk == nil {
		return false, nil
	}
	if len(chunk) == 0 {
		return true, nil
	}
	ch, size := utf8.DecodeRune(chunk)
	if !d.ucs || size != 4 {
		n, _, err := d.encoder.Transform(d.buffer, chunk, false)
		if n != 0 {
			if _, e := d.w.Write(d.buffer[:n]); e != nil {
				return false, e
			}
			d.wrote = true
		}
		if err == nil {
			return true, nil
		}
	}
	if !d.translit {
		return false, nil
	}
	n, _, err := d.encoder.Transform(d.buffer, []byte(transliterate(ch)), false)
	if err != nil {
		return false, nil
	}
	_, err = d.w.Write(d.buffer[:n])
	d.wrote = true
	return true, err
}

func (d *destination) finish() error {
	if !d.wrote {
		return nil
	}
	n, _, err := d.encoder.Transform(d.buffer, nil, true)
	if err != nil {
		return err
	}
	_, err = d.w.Write(d.buffer[:n])
	return err
}

func (c converter) convert(w io.Writer, r io.Reader) error {
	dec := c.decoder()
	src := make([]byte, 32768)
	dst := destination{encoder: c.dst.NewEncoder(), w: w, buffer: make([]byte, 4*len(src)+8), ucs: strings.HasPrefix(key(c.to), "ucs2"), translit: c.translit}
	var pos int64
	ignored := false
	left := 0
	for {
		n, readErr := r.Read(src[left:])
		data := src[:left+n]
		for len(data) > 0 {
			chunk, consumed := dec.next(data, pos)
			if consumed == 0 {
				break
			}
			ok, err := dst.put(chunk)
			if err != nil {
				return err
			}
			if !ok {
				if !c.drop && !c.ignore {
					return illegal(pos)
				}
				ignored = true
			}
			pos += int64(consumed)
			data = data[consumed:]
		}
		left = copy(src, data)
		if readErr != nil {
			if readErr != io.EOF {
				return readErr
			}
			if left != 0 {
				return incomplete()
			}
			break
		}
		if left == len(src) {
			return illegal(pos)
		}
	}
	if err := dst.finish(); err != nil {
		return err
	}
	if ignored && !c.drop {
		return illegal(pos)
	}
	return nil
}

func validReplacement(from string, b []byte) bool {
	switch from {
	case "utf32", "utf32le", "utf32be":
		return string(b) == "\xfd\xff\x00\x00" || string(b) == "\x00\x00\xff\xfd"
	case "gb18030":
		return string(b) == "\x841\xa47"
	}
	return false
}

var substitutions = map[rune]string{
	'£': "GBP", '¥': "JPY", '¢': "c", '·': ".", '¼': " 1/4 ", '½': " 1/2 ", '¾': " 3/4 ",
	'ß': "ss", 'Æ': "AE", 'æ': "ae", 'Œ': "OE", 'œ': "oe", 'ø': "o", 'Ø': "O", 'Ł': "L", 'ł': "l",
	'€': "EUR", '©': "(C)", '®': "(R)", '™': "(TM)", '…': "...", '–': "-", '\u2014': "--",
	'‘': "'", '’': "'", '“': "\"", '”': "\"",
}

func transliterate(ch rune) string {
	if s, ok := substitutions[ch]; ok {
		return s
	}
	var out strings.Builder
	for _, r := range norm.NFKD.String(string(ch)) {
		if unicode.Is(unicode.Mn, r) {
			continue
		}
		if r >= 128 {
			return "?"
		}
		out.WriteRune(r)
	}
	return out.String()
}
