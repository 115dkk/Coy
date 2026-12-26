// A hook for PreToolUse: refuses to write to a .env file.
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path"
	"strings"
)

func main() {
	var call struct {
		Input struct {
			Path string `json:"file_path"`
		} `json:"tool_input"`
	}
	if err := json.NewDecoder(os.Stdin).Decode(&call); err != nil {
		fmt.Fprintln(os.Stderr, "the guard cannot read its input:", err)
		os.Exit(1)
	}
	if path.Base(strings.ReplaceAll(call.Input.Path, `\`, "/")) == ".env" {
		fmt.Fprintln(os.Stderr, "Secrets stand in .env. Ask the person to change it.")
		os.Exit(2)
	}
}
