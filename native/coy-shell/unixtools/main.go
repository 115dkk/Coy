// SPDX-License-Identifier: Apache-2.0

package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

func main() { os.Exit(run(os.Args)) }

func toolName(s string) string { return strings.TrimSuffix(strings.ToLower(filepath.Base(s)), ".exe") }

func run(argv []string) int {
	for i := 0; i < len(argv) && i < 2; i++ {
		name, args := toolName(argv[i]), argv[i+1:]
		switch name {
		case "gzip", "gunzip", "zcat":
			return runGzip(name, args)
		case "bzip2", "bunzip2", "bzcat":
			return runBzip(name, args)
		case "zip":
			return runZip(args)
		case "unzip":
			return runUnzip(args)
		case "iconv":
			return runIconv(args)
		}
	}
	fmt.Fprintln(os.Stderr, "usage: unixtools {gzip|gunzip|zcat|bzip2|bunzip2|bzcat|zip|unzip|iconv} [arguments...]")
	return 1
}
