# The same hook in seven languages

Each of these refuses to write to a `.env` file. [docs/hooks.md](../../hooks.md) explains what a hook is given and what it answers.

|             | Build                                                | Needs                                             |
| :---------- | :--------------------------------------------------- | :------------------------------------------------ |
| `guard.go`  | `go build -ldflags="-s -w" -o guard guard.go`        | nothing                                           |
| `guard.rs`  | `cargo build --release`                              | the crate `serde_json`                            |
| `guard.c`   | `cc -O2 -o guard guard.c -lcjson`                    | [cJSON](https://github.com/DaveGamble/cJSON)      |
| `guard.cpp` | `c++ -O2 -std=c++17 -o guard guard.cpp`              | [nlohmann/json](https://github.com/nlohmann/json) |
| `guard.mjs` | none: `"command": "node", "args": ["…/guard.mjs"]`   | Node or Bun                                       |
| `guard.ts`  | none: `"command": "bun", "args": ["…/guard.ts"]`     | Bun, or Node from 22.18                           |
| `guard.py`  | none: `"command": "python3", "args": ["…/guard.py"]` | Python 3                                          |

`node --test scripts/hook-examples.test.mjs` tries the scripts. With `COY_HOOK_EXAMPLES=all` it builds and tries Go, Rust, C and C++ as
well, where their compilers are. It fetches nothing, so the libraries have to be there.
