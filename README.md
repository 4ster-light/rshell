# RShell

A command-line shell built from scratch in Rust, paired with a set of coreutils
that run both in-process inside the shell and as standalone binaries.

## Features

- Interactive REPL with a colored, `~`-aware prompt, line editing, persistent
  history (`~/.rshell_history`), inline history hints, command & path tab
  completion, and `Ctrl+C` (`SIGINT`) handling
- Clean non-interactive `-c`, script-file, and piped `stdin` execution
- Lexer & parser with `'single'` and `"double"` quotes, `\` escapes, `#`
  comments, `~` expansion, and `$VAR` / `${VAR}` / `$?` expansion
- Pipelines (`|`), I/O redirections (`<`, `>`, `>>`, `2>`, `2>>`, `2>&1`), and
  command lists (`;`, `&&`, `||`) working seamlessly across built-ins,
  in-process coreutils, and external commands
- Shell built-ins: `cd` (including bare `cd`, `cd -`, `cd ~/...`), `exit [code]`,
  `export`, `unset`, `type`, `help`, `~`, `..`
- Coreutils executed **in-process** by the shell with injectable `Io` streams
  (no fork/exec for built-ins): `echo`, `cat`, `pwd`, `cp`, `ls`, `mkdir`,
  `rm`, `mv`, `touch`
- The same coreutils compiled as standalone binaries
- Any command the shell does not provide falls back to `$PATH`

## Project layout

```
rshell/
├── Cargo.toml                 # workspace root + shared lints
├── .github/workflows/ci.yml   # fmt, clippy & test CI
├── shell/
│   ├── Cargo.toml
│   ├── src/
│   │   ├── main.rs            # REPL, prompt, SIGINT, -c & script runner
│   │   ├── editor.rs          # rustyline editor, history & tab completion
│   │   ├── state.rs           # safe shell env overrides, OLDPWD, exit status
│   │   ├── parser.rs          # lexer, AST parser & word expansion
│   │   ├── executor.rs        # pipelines, redirections & command dispatch
│   │   └── builtins.rs        # stateful built-ins
│   └── tests/
│       └── shell_e2e.rs       # end-to-end shell tests
└── coreutils/
    ├── Cargo.toml
    ├── src/
    │   ├── lib.rs             # Io contract, dispatch table & CLI helper
    │   ├── cat.rs
    │   ├── cp.rs
    │   ├── echo.rs
    │   ├── ls.rs
    │   ├── mkdir.rs
    │   ├── mv.rs
    │   ├── pwd.rs
    │   ├── rm.rs
    │   ├── touch.rs
    │   └── bin/               # standalone binaries (one per utility)
    └── tests/
        └── cli.rs             # standalone binary integration tests
```

## Requirements

- Rust 1.87+ (Edition 2024 + `std::io::pipe`)
- Cargo

## Build and run

```sh
# Build everything
cargo build --workspace

# Run the interactive shell
cargo run -p rshell

# Run a single command string
cargo run -p rshell -- -c 'echo "hello world" | cat'

# Run a script file
cargo run -p rshell -- script.rsh

# Run all unit and integration tests
cargo test --workspace
```

Release build:

```sh
cargo build --release --workspace
./target/release/rshell
```

## Shell built-ins

Implemented in `shell/src/builtins.rs`. They mutate or inspect shell state
directly, so they run in-process on the shell state.

| Command | Description |
| --- | --- |
| `cd [dir]` | Change directory (`cd` goes to `$HOME`, `cd -` toggles `$OLDPWD`, `cd ~/...` expands home). |
| `~` / `..` | Shortcuts for changing to `$HOME` / the parent directory. |
| `export [KEY[=VAL]...]` | List or set exported environment variables. |
| `unset <KEY...>` | Remove environment variables from the shell environment. |
| `type <name...>` | Identify whether a command is a built-in, in-process coreutil, or `$PATH` binary. |
| `help` | List available shell built-ins and in-process coreutils. |
| `exit [code]` | Exit the shell with `code` (defaults to last exit status `$?`). |

## Coreutils

| Utility | Description |
| --- | --- |
| `echo [-n] [args...]` | Print arguments separated by spaces; `-n` omits the newline. |
| `cat [file...]` | Concatenate files to stdout. No files or `-` reads stdin. |
| `pwd` | Print the current working directory. |
| `ls [-a\|-A\|-l\|-1] [path...]` | List directory contents (dotfiles, long format with permissions and sizes). |
| `mkdir [-p] <dir...>` | Create directories (`-p` creates parents and succeeds if present). |
| `cp [-r\|-R] <src...> <dst>` | Copy files and (with `-r`/`-R`) directories recursively. |
| `mv [-f\|-n] <src...> <dst>` | Move/rename files and directories (with cross-device fallback and `-n` no-clobber). |
| `rm [-r\|-R\|-f\|-d] <path...>` | Remove files or directories (with protection against removing `/`, `.`, `..`). |
| `touch [-c] <file...>` | Create empty files or update modification timestamps (`-c` skips missing files). |

Inside the shell these are dispatched directly through
`coreutils::run_with(name, args, &mut io)` — no child process is spawned, and
they participate in pipes and file redirections through `coreutils::Io`.

### Standalone binaries

Every utility also has a binary wrapper, built automatically with the workspace:

```sh
./target/debug/echo -n "hello "
./target/debug/cat some-file.txt
./target/debug/pwd
./target/debug/ls -la
./target/debug/mkdir -p tmp/a/b
./target/debug/touch tmp/a/b/note.txt
./target/debug/cp -r tmp/a tmp/a-copy
./target/debug/mv tmp/a-copy tmp/a-moved
./target/debug/rm -rf tmp
```

Or install them into `~/.cargo/bin`:

```sh
# All utilities
cargo install --path coreutils

# Just one
cargo install --path coreutils --bin echo
```

> Installing these will shadow system coreutils if `~/.cargo/bin` comes first on
> `$PATH`. Pick the utilities you want deliberately.

## Adding a new utility

1. Create `coreutils/src/<name>.rs` exposing
   `pub fn run(args: &[String], io: &mut coreutils::Io<'_>) -> std::io::Result<i32>`.
   The integer is the exit status.
2. Register the module, add it to `BUILTINS`, and add one arm to `dispatch` in
   `coreutils/src/lib.rs`.
3. Add `coreutils/src/bin/<name>.rs`:

   ```rust
   fn main() {
       coreutils::cli("<name>");
   }
   ```

The shell picks it up automatically: `is_builtin`, `help`, `type`, tab
completion, and `run_with` all use the same dispatch table.

## Design

Every coreutil implements the same injectable I/O contract:

```rust
fn(&[String], &mut coreutils::Io<'_>) -> io::Result<i32>
```

- **Testable in-memory**: unit tests pass `Cursor` and `Vec<u8>` buffers via
  `Io::new(...)` to assert exact stdout, stderr, and exit codes.
- **Composable in pipelines**: the shell wires `std::io::pipe()` readers/writers
  and redirected `File` handles directly into `Io` so in-process utilities pipe
  cleanly to and from both each other and external `$PATH` binaries.
- **100% safe Rust**: the workspace forbids `unsafe_code`; shell environment
  mutations (`export`/`unset`/`OLDPWD`) live in `ShellState` rather than
  mutating the process-wide environment.

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file
for details.

## Sponsor

If you like this project, consider supporting me by buying me a coffee.

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/B0B41HVJUR)
