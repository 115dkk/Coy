// SPDX-License-Identifier: Apache-2.0

package main

import (
	"bytes"
	"strings"
	"testing"
	"testing/iotest"
)

func TestIconv(t *testing.T) {
	for _, tc := range []struct{ opts, in, out, err string }{
		{"-tUTF_16", "a한", "\xff\xfea\x00\x5c\xd5", ""},
		{"-fUTF-16", "\xfe\xff\x00a\xd5\x5c", "a한", ""},
		{"-fUTF-16", "\xff\xfea\x00", "a", ""},
		{"-fUTF-16LE", "a\x00\x00\xdc", "a", "illegal input sequence at position 2"},
		{"-tUCS-2", "a😀", "a\x00", "illegal input sequence at position 1"},
		{"-tUTF-32", "A", "\xff\xfe\x00\x00A\x00\x00\x00", ""},
		{"-fcp_949 -tutf8", "\xc7\xd1\xb1\xdb", "한글", ""},
		{"-fMS949", "\x81A", "갂", ""},
		{"-fuhc -tASCII", "a\xc7\xd1", "a", "illegal input sequence at position 1"},
		{"-fLATIN1", "\x80", "\u0080", ""},
		{"-fCP1252", "\x80", "€", ""},
		{"-tASCII//TRANSLIT", "café ß 한글", "cafe ss ??", ""},
		{"-tASCII//IGNORE", "a한b", "ab", "illegal input sequence at position 5"},
		{"-c -tASCII", "a한b", "ab", ""},
		{"-c -fUTF8", "ab\xff\x00", "ab\x00", ""},
		{"-fUTF8", "한\xff글", "한", "illegal input sequence at position 3"},
		{"-fUTF8", "a\xe2\x82", "a", "incomplete character or shift sequence at end of buffer"},
		{"-fUTF8", "a�", "a�", ""},
	} {
		t.Run(tc.opts, func(t *testing.T) {
			status, out, diag := invoke(t, []byte(tc.in), append([]string{"iconv"}, strings.Fields(tc.opts)...)...)
			want, code := "", 0
			if tc.err != "" {
				want = "iconv: " + tc.err + "\n"
				code = 1
			}
			if status != code || out != tc.out || diag != want {
				t.Fatalf("%d %q %q", status, out, diag)
			}
		})
	}
}

func TestShortReads(t *testing.T) {
	for _, name := range []string{"UTF-8", "utf16", "utf32", "cp949", "shift_jis", "cp932", "gbk", "cp936", "big5", "gb18030", "euc-jp"} {
		t.Run(name, func(t *testing.T) {
			c := converter{from: name, to: "UTF-8", src: charset(name), dst: charset("UTF-8")}
			text := "a日本語\n"
			b, err := c.src.NewEncoder().Bytes([]byte(text))
			if err != nil {
				t.Fatal(err)
			}
			var out bytes.Buffer
			if err := c.convert(&out, iotest.OneByteReader(bytes.NewReader(b))); err != nil || out.String() != text {
				t.Fatalf("%q %v", out.String(), err)
			}
		})
	}
}

func TestErrorAcrossBuffer(t *testing.T) {
	data := strings.Repeat("a", 32767) + "한글"
	status, out, diag := invoke(t, []byte(data+"\xff"), "iconv")
	if status != 1 || out != data || diag != "iconv: illegal input sequence at position 32773\n" {
		t.Errorf("%d %d %q", status, len(out), diag)
	}
}
