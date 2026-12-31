// SPDX-License-Identifier: Apache-2.0

package main

import (
	"encoding/binary"
	"os"
	"path/filepath"
	"syscall"
	"time"
	"unicode/utf16"
)

func setTime(f *os.File, stamp time.Time) error {
	t := syscall.NsecToFiletime(stamp.UnixNano())
	return syscall.SetFileTime(syscall.Handle(f.Fd()), nil, &t, &t)
}

func makeLink(root *os.Root, name, target string) error {
	// Set a relative symlink reparse point on a confined handle. A path-based
	// CreateSymbolicLink would reopen every parent outside os.Root.
	f, err := root.OpenFile(name, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0644)
	if err != nil {
		return err
	}
	defer f.Close()
	units := utf16.Encode([]rune(filepath.FromSlash(target)))
	data := make([]byte, 20+2*len(units))
	binary.LittleEndian.PutUint32(data, syscall.IO_REPARSE_TAG_SYMLINK)
	binary.LittleEndian.PutUint16(data[4:], uint16(len(data)-8))
	binary.LittleEndian.PutUint16(data[10:], uint16(2*len(units)))
	binary.LittleEndian.PutUint16(data[14:], uint16(2*len(units)))
	binary.LittleEndian.PutUint32(data[16:], 1)
	for i, u := range units {
		binary.LittleEndian.PutUint16(data[20+2*i:], u)
	}
	const fsctlSetReparsePoint = 0x900a4
	var returned uint32
	err = syscall.DeviceIoControl(syscall.Handle(f.Fd()), fsctlSetReparsePoint, &data[0], uint32(len(data)), nil, 0, &returned, nil)
	if err != nil {
		f.Close()
		root.Remove(name)
	}
	return err
}

func terminal(f *os.File) bool {
	var mode uint32
	return syscall.GetConsoleMode(syscall.Handle(f.Fd()), &mode) == nil
}
