// SPDX-License-Identifier: Apache-2.0

package main

import (
	"os"
	"syscall"
	"time"
	"unsafe"
)

func setTime(f *os.File, stamp time.Time) error {
	tv := syscall.NsecToTimeval(stamp.UnixNano())
	return syscall.Futimes(int(f.Fd()), []syscall.Timeval{tv, tv})
}

func makeLink(root *os.Root, name, target string) error {
	return root.Symlink(target, name)
}

func terminal(f *os.File) bool {
	var term syscall.Termios
	_, _, err := syscall.Syscall(syscall.SYS_IOCTL, f.Fd(), syscall.TCGETS, uintptr(unsafe.Pointer(&term)))
	return err == 0
}
