// SPDX-License-Identifier: Apache-2.0

package main

import (
	"fmt"
	"os"
	"path"
	"syscall"
	"time"
	"unsafe"
)

func setTime(f *os.File, stamp time.Time) error {
	tv := syscall.NsecToTimeval(stamp.UnixNano())
	return syscall.Futimes(int(f.Fd()), []syscall.Timeval{tv, tv})
}

func makeLink(root *os.Root, name, target string) error {
	// Go 1.24 has no Root.Symlink. Pin the parent across the call.
	dir, err := root.Open(path.Dir(name))
	if err != nil {
		return err
	}
	defer dir.Close()
	return os.Symlink(target, fmt.Sprintf("/proc/self/fd/%d/%s", dir.Fd(), path.Base(name)))
}

func terminal(f *os.File) bool {
	var term syscall.Termios
	_, _, err := syscall.Syscall(syscall.SYS_IOCTL, f.Fd(), syscall.TCGETS, uintptr(unsafe.Pointer(&term)))
	return err == 0
}
