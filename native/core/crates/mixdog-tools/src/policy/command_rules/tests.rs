//! Tables of command lines and what the lists make of them.

use mixdog_protocol::command_rules::ForbiddenCommand;
use serde_json::json;

use super::*;

const POSIX: Reading = Reading::POSIX;
const POWERSHELL: Reading = Reading::POWERSHELL;
const GIT_BASH: Reading = Reading { shell: Shell::Posix, windows: true };

fn rules(allow: &[&str], deny: &[&str]) -> CommandRules {
    let deny = deny.iter().map(|command| ForbiddenCommand { command: (*command).to_owned(), message: None }).collect();
    CommandRules { allow: allow.iter().map(|command| (*command).to_owned()).collect(), deny }
}

/// `(rule, line)`: one rule on the forbidden list forbids each line of `caught` and none of `free`.
#[track_caller]
fn forbids(reading: Reading, caught: &[(&str, &str)], free: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (lines, wanted) in [(caught, true), (free, false)] {
        for (rule, line) in lines {
            let judged = judge(line, reading, &rules(&[], &[rule]));
            if matches!(judged.judgement, Judgement::Forbidden { .. }) != wanted {
                wrong.push(format!("rule `{rule}`, line `{line}`: wanted forbidden = {wanted}\n{:?}", judged.parts));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `(rules, line)`: the allowed list with these rules, parted by commas, allows each line of `through` and none of `held`.
#[track_caller]
fn allows(reading: Reading, through: &[(&str, &str)], held: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (lines, wanted) in [(through, true), (held, false)] {
        for (list, line) in lines {
            let list: Vec<&str> = list.split(", ").collect();
            let judged = judge(line, reading, &rules(&list, &[]));
            if (judged.judgement == Judgement::Allowed) != wanted {
                wrong.push(format!("rules {list:?}, line `{line}`: wanted allowed = {wanted}\n{:?}", judged.parts));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn encoded(script: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
}

// ---- the forbidden list ----

#[test]
fn the_program_its_subcommands_and_its_options_are_found_wherever_they_stand() {
    forbids(
        POSIX,
        &[
            ("git push", "git push"),
            ("git push", "git -C app push origin main"),
            ("git push", "git --no-pager -c color.ui=never push"),
            ("git push", "git --git-dir=.git --work-tree . push"),
            ("git push", "/usr/bin/git push"),
            ("git push", "git.exe push"),
            ("/usr/bin/git push", "git push"),
            ("git push --force", "git -C dir push --force"),
            ("git push --force", "git push origin main --force"),
            ("git push --force", "git push -f origin main"),
            ("git push --force", "git push -uf origin main"),
            ("git push -f", "git push --force"),
            ("git push --force*", "git push --force-with-lease=main"),
            ("git push origin main", "git push --force origin main"),
            ("git push * main", "git push origin main"),
            ("git push origin +*", "git push origin +main"),
            ("git commit --no-verify", "git commit -anm x"),
            ("npm publish", "npm --prefix app publish"),
            ("npm run deploy:*", "npm run deploy:prod"),
            ("cargo publish", "cargo +nightly publish"),
            ("curl -X DELETE", "curl -s https://a.b/c -X DELETE"),
            ("curl -X DELETE", "curl -XDELETE https://a.b/c"),
            ("docker compose down -v", "docker compose -f x.yml down -v"),
            ("kubectl delete", "kubectl -n prod delete pod x"),
            ("find -delete", "find . -name '*.o' -delete"),
            ("dd", "dd if=/dev/zero of=/dev/sda"),
            ("*", "ls"),
        ],
        &[
            ("git push", "git commit -m push"),
            ("git push", "git -C push status"),
            ("git push", "git log --grep push"),
            ("git push", "git stash push"),
            ("git push", "echo git push"),
            ("git push", "echo 'git push'"),
            ("git push", "git commit -m 'git push; git push'"),
            ("git push", "gitx push"),
            ("git push --force", "git push origin main"),
            ("git push --force", "git push --force-with-lease"),
            ("git push --force", "git push origin +main"),
            ("git push origin main", "git push origin dev"),
            ("git push main", "git push origin main"),
            ("npm run deploy:*", "npm run deploy"),
            ("find -delete", "find . -maxdepth 1 -type f -ls"),
            ("curl -X DELETE", "curl -X POST https://a.b/DELETE"),
            ("dd", "add"),
        ],
    );
}

/// `rm -rf` is both options in any spelling: apart, turned round, in a longer bundle, by their long names, also cut short as `rm` takes them.
#[test]
fn the_options_of_rm_are_the_same_in_every_spelling() {
    forbids(
        POSIX,
        &[
            ("rm -rf", "rm -rf build"),
            ("rm -rf", "rm -fr build"),
            ("rm -rf", "rm -r -f build"),
            ("rm -rf", "rm build -r -f"),
            ("rm -rf", "rm -Rf build"),
            ("rm -rf", "rm -rfv build"),
            ("rm -rf", "rm --recursive --force build"),
            ("rm -rf", "rm --rec -f build"),
            ("rm -rf", "rm -r --force build"),
            ("rm --recursive --force", "rm -rf build"),
            ("rm -r", "rm -rf build"),
            ("rm -rf /", "rm -rf --no-preserve-root /"),
            ("rm", "rm x"),
        ],
        &[
            ("rm -rf", "rm -r build"),
            ("rm -rf", "rm -f build"),
            ("rm -rf", "rm rf"),
            ("rm -rf", "rmdir build"),
            ("rm -rf /", "rm -rf build"),
            ("rm -rf", "grep -r 'rm -rf' ."),
            ("rm -rf", "git rm -r --cached x"),
        ],
    );
}

#[test]
fn every_command_of_a_line_counts() {
    let rule = "git push";
    let lines = [
        "npm test && git push",
        "npm test || git push",
        "npm test; git push",
        "npm test;git push",
        "npm test & git push",
        "npm test\ngit push",
        "npm test\r\ngit push\r\n",
        "yes | git push",
        "yes |& git push",
        "(cd app && git push)",
        "{ cd app; git push; }",
        "! git push",
        "echo $(git push)",
        "echo \"done: $(git push)\"",
        "echo `git push`",
        "echo \"`git push`\"",
        "echo \"${x:-$(git push)}\"",
        "echo $(echo $(echo $(git push)))",
        "diff <(git push) x",
        "tee >(git push)",
        "x=$(git push)",
        "export x=$(git push)",
        "FOO=1 BAR=2 git push",
        "if true; then git push; fi",
        "for d in a b; do git -C \"$d\" push; done",
        "while read d; do git push; done < list",
        "case $1 in a) git push;; b) ls;; esac",
        "f() { git push; }; f",
        "function f { git push; }",
        "[[ -d .git ]] && git push",
        "a=(1 $(git push))",
        "echo $((1 + $(git push)))",
        "git push > log.txt 2>&1",
        "> log.txt git push",
        "git \\\n  push",
        "gi\\\nt push",
        "g'i't pu\"s\"h",
        "\\git push",
        "$'git' push",
        "$'\\x67it' push",
        "cat <<EOF\n$(git push)\nEOF",
        "cat <<EOF && git push\ntext\nEOF",
        "cat <<EOF\ntext\nEOF\ngit push",
        "cat <<-'EOF'\n\tgit pull\n\tEOF\ngit push",
        "# a comment\ngit push",
        "ls # git pull\ngit push",
    ];
    forbids(POSIX, &lines.map(|line| (rule, line)), &[]);
    let lines = [
        "npm test # && git push",
        "# git push",
        "cat <<'EOF'\ngit push\n$(git push)\nEOF",
        "cat <<EOF\ngit push\nEOF",
        "echo '$(git push)'",
        "echo \"\\$(git push)\"",
        "echo \\`git push\\`",
        "echo a;echo git push",
        "[[ git == push ]]",
        "for git in push; do ls; done",
    ];
    forbids(POSIX, &[], &lines.map(|line| (rule, line)));
}

#[test]
fn what_a_command_runs_counts_as_well() {
    let rule = "rm -rf";
    let lines = [
        "sudo rm -rf x",
        "sudo -u app -E rm -rf x",
        "sudo --user=app -- rm -rf x",
        "sudo A=1 rm -rf x",
        "sudo --unknown rm -rf x",
        "sudo --unknown value rm -rf x",
        "doas -u app rm -rf x",
        "env rm -rf x",
        "env -i -u HOME A=1 rm -rf x",
        "env -S 'rm -rf x'",
        "nice -n 10 rm -rf x",
        "nice -10 rm -rf x",
        "nohup rm -rf x &",
        "timeout 5 rm -rf x",
        "timeout -k 1 --signal=KILL 5s rm -rf x",
        "time rm -rf x",
        "command rm -rf x",
        "exec rm -rf x",
        "setsid -f rm -rf x",
        "stdbuf -oL rm -rf x",
        "busybox rm -rf x",
        "ls | xargs rm -rf",
        "ls | xargs -n1 -P 4 rm -rf",
        "ls | xargs -0 -I {} rm -rf {}",
        "find . -name x -exec rm -rf {} +",
        "find . -name x -exec rm -rf {} \\;",
        "find . -exec true \\; -execdir rm -rf {} \\;",
        "fd x -x rm -rf",
        "parallel rm -rf ::: a b",
        "strace -f -o log rm -rf x",
        "time { rm -rf x; }",
        "echo $(case x in x) rm -rf x;; esac)",
        "eval rm -rf x",
        "eval 'rm -rf x'",
        "trap 'rm -rf x' EXIT",
        "watch -n 5 rm -rf x",
        "bash -c 'rm -rf x'",
        "bash -lc 'rm -rf x'",
        "bash -x -c 'rm -rf x'",
        "/bin/sh -c \"rm -rf x\"",
        "bash -o pipefail -c 'rm -rf x'",
        "bash -c \"bash -c 'rm -rf x'\"",
        "bash -c \"cd a && sudo sh -c 'ls; rm -rf x'\"",
        "sudo timeout 5 env A=1 bash -c 'rm -rf x'",
        "bash <<EOF\nrm -rf x\nEOF",
        "bash <<< 'rm -rf x'",
        "echo 'rm -rf x' | bash",
        "cat <<'EOF' | sudo bash\nrm -rf x\nEOF",
        "su -c 'rm -rf x' app",
        "flock /tmp/l rm -rf x",
        "flock /tmp/l -c 'rm -rf x'",
        "ssh host rm -rf x",
        "ssh -p 22 app@host 'cd a && rm -rf x'",
        "pwsh -c 'rm -r -fo x'",
        "cmd /c \"echo a & rm -rf x\"",
    ];
    forbids(POSIX, &lines.map(|line| (rule, line)), &[]);
    let lines = [
        "sudo echo rm -rf x",
        "timeout 5 echo rm -rf x",
        "command -v rm",
        "find . -name rm -o -name -rf",
        "bash -c 'echo \"rm -rf x\"'",
        "echo 'rm -rf x' | cat",
        "xargs grep rm -rf",
        "python3 rm -rf",
    ];
    forbids(POSIX, &[], &lines.map(|line| (rule, line)));
    forbids(POSIX, &[("./deploy.sh", "bash scripts/deploy.sh prod"), ("deploy.sh prod", ". ./deploy.sh prod")], &[("deploy.sh", "bash -n x deploy.sh")]);
    // The carrier itself may be the forbidden one, or both together.
    forbids(POSIX, &[("sudo", "ls && sudo ls"), ("sudo rm", "sudo rm x"), ("bash -c", "bash -c ls")], &[("sudo rm", "sudo ls rm"), ("sudo rm", "rm x")]);
}

/// The search goes on as well as it can where the line cannot be read whole.
#[test]
fn a_line_that_ends_in_the_middle_is_searched_all_the_same() {
    let lines = [
        "git push 'abc",
        "echo \"abc && $(git push",
        "git push &&",
        "git push |",
        "git push \\",
        "bash -c 'git push",
        "(git push",
        "if true; then git push",
        "bash <<EOF\ngit push",
        "echo `git push",
        "echo ) ; git push",
    ];
    forbids(POSIX, &lines.map(|line| ("git push", line)), &[]);
}

#[test]
fn powershell_names_and_their_short_ones_are_the_same() {
    forbids(
        POWERSHELL,
        &[
            ("rm -rf", "rm -r -fo build"),
            ("rm -rf", "Remove-Item -Recurse -Force build"),
            ("rm -rf", "ri build -Force -Rec"),
            ("rm -rf", "del -Recurse:$true -Force build"),
            ("rm -rf", "rm -rf build"),
            ("Remove-Item -Recurse", "rmdir -r build"),
            ("Remove-Item -Recurse -Force", "erase -recurse -force build"),
            ("Remove-Item", "DEL x"),
            ("ri", "Remove-Item x"),
            ("Set-ExecutionPolicy Bypass", "Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass"),
            ("iwr", "Invoke-WebRequest https://a.b"),
            ("git push --force", "GIT.EXE Push --Force"),
            ("git push", "& 'C:\\Program Files\\Git\\cmd\\git.exe' push"),
            ("git push", "& \"C:\\Program Files\\Git\\cmd\\git.exe\" push origin"),
            ("C:\\Tools\\git.exe push", "git push"),
            ("npm publish", "npm.cmd publish"),
            ("taskkill /f", "taskkill /IM x.exe /F"),
            ("format", "format C: /q"),
        ],
        &[
            ("rm -rf", "Remove-Item -Recurse build"),
            ("rm -rf", "Remove-Item -Force x"),
            ("rm", "Get-ChildItem rm"),
            ("git push", "git commit -m push"),
            ("git push", "Write-Output 'git push'"),
            ("git push", "\"git push\""),
        ],
    );
}

#[test]
fn every_command_of_a_powershell_line_counts() {
    let encoded = format!("powershell -NoProfile -enc {}", encoded("cd app; git push"));
    let lines = [
        "npm test; git push",
        "npm test && git push",
        "npm test || git push",
        "npm test\ngit push",
        "npm test\r\ngit push",
        "'y' | git push",
        "$out = git push 2>&1",
        "$out = (git push)",
        "Write-Output $(git push)",
        "Write-Output \"done: $(git push)\"",
        "if ($LASTEXITCODE -eq 0) { git push }",
        "if (git push) { 'ok' } else { 'no' }",
        "npm test; if (-not $?) { return }; git push",
        "foreach ($d in 'a','b') { git -C $d push }",
        "try { git push } catch { throw }",
        "function Publish { git push }",
        "1..3 | ForEach-Object { git push }",
        "1..3 | % { git push }",
        "Get-ChildItem | foreach { git push }",
        "Start-Job { git push }",
        "Invoke-Command -ScriptBlock { git push }",
        "& { git push }",
        "& git push",
        ". git push",
        "@(git push)",
        "@{ a = git push }",
        "Invoke-Expression 'git push'",
        "iex \"git push\"",
        "Start-Process git -ArgumentList 'push','--force'",
        "start git 'push origin'",
        "powershell -Command \"git push\"",
        "powershell -NoProfile -ExecutionPolicy Bypass -c git push",
        "pwsh -c { git push }",
        "powershell \"git push\"",
        "cmd /c \"cd app && git push\"",
        "cmd /c git push",
        "cmd /d /s /c \"git push > log.txt\"",
        "cmd /c \"if exist .git git push\"",
        "bash -c 'git push'",
        "'git push' | bash",
        "@'\ngit push\n'@ | powershell -Command -",
        "wsl git push",
        "wsl -d Ubuntu -- git push",
        "git `\n  push",
        "g`it push",
        "gi't' push",
        "git --% push origin",
        "<# git pull #> git push",
        "# git pull\ngit push",
        "@'\ngit pull\n'@ | Out-Null; git push",
        "@\"\n$(git push)\n\"@",
        "git push > log.txt",
        "npm test & git push",
        "git push 'open",
        "if ($x) { git push",
        "python - <<'EOF'\nprint(1)\nEOF\ngit push",
        "python - <<EOF | git push\nprint(1)\nEOF",
        encoded.as_str(),
    ];
    forbids(POWERSHELL, &lines.map(|line| ("git push", line)), &[]);
    let lines = [
        "@'\ngit push\n'@ | Set-Content x",
        "@\"\ngit push\n\"@ | Set-Content x",
        "'$(git push)'",
        "\"`$(git push)\"",
        "<# git push #> npm test",
        "npm test # git push",
        "$git = 'push'",
        "python - <<'EOF'\ngit push\nEOF\nnpm test",
        "$x.git.push()",
    ];
    forbids(POWERSHELL, &[], &lines.map(|line| ("git push", line)));
}

#[test]
fn cmd_and_git_bash_on_windows_know_no_capital_letters() {
    forbids(
        GIT_BASH,
        &[("git push", "GIT push"), ("rd /s", "cmd //c 'rd /s /q x'"), ("del /s", "cmd /c \"DEL /S x\""), ("del", "cmd /c \"for %i in (a b) do del %i\"")],
        &[("rd /s", "cmd /c \"rd x\""), ("del", "cmd /c \"echo del\"")],
    );
    forbids(POSIX, &[], &[("git push", "GIT push")]);
}

#[test]
fn a_line_of_brackets_or_of_carriers_uses_up_nothing() {
    let deep = |open: &str, close: &str, times: usize| format!("{}git push{}", open.repeat(times), close.repeat(times));
    for (open, close) in [("$(", ")"), ("(", ")"), ("\"$(", ")\""), ("{ (", ") }"), ("sudo ", ""), ("sudo --x ", ""), ("sudo --x sudo ", ""), ("`", "`")] {
        for reading in [POSIX, POWERSHELL] {
            let judged = judge(&deep(open, close, 5_000), reading, &rules(&["git push", "sudo"], &[]));
            assert_ne!(judged.judgement, Judgement::Allowed, "{open}");
        }
    }
    let nested = [deep("( ", " )", 1_000), deep("echo $(", ")", 1_000)];
    forbids(POSIX, &nested.each_ref().map(|line| ("git push", line.as_str())), &[]);
}

// ---- the allowed list ----

#[test]
fn a_command_is_allowed_that_begins_with_a_rules_words() {
    allows(
        POSIX,
        &[
            ("cargo test", "cargo test"),
            ("cargo test", "cargo test -p coy --locked"),
            ("cargo test", "/root/.cargo/bin/cargo test"),
            ("cargo test", "cargo 'test'"),
            ("npm run test:*", "npm run test:unit"),
            ("npm test", "npm test -- \"$NAME\""),
            ("npm test", "npm test -- \"${NAME:-all}\" src/*.js"),
            ("npm test", "npm test 2>&1"),
            ("npm test", "npm test > /dev/null 2>&1"),
            ("npm test", "npm test &>/dev/null"),
            ("npm test", "npm test < input.txt"),
            ("npm test", "npm test &"),
            ("npm test", "npm \\\n  test"),
            ("npm test", "npm test # the quick ones"),
            ("npm test", "\n  npm test  \n"),
            ("./gradlew build", "./gradlew build"),
            ("./scripts/*", "./scripts/check.sh --all"),
            ("cat", "cat <<'EOF'\nrm -rf / > x\nEOF"),
            ("cat", "cat <<EOF\n$HOME\nEOF"),
            ("echo", "echo $'a\\tb'"),
        ],
        &[
            ("cargo test", "cargo build"),
            ("cargo test", "cargo"),
            ("cargo test", "cargo testing"),
            ("cargo test", "cargo --locked test"),
            ("cargo test", "xcargo test"),
            ("npm run test:*", "npm run build"),
            ("./gradlew build", "gradlew build"),
            ("./gradlew build", "../gradlew build"),
            ("git branch -d", "git branch -D x"),
            ("npm test", ""),
            ("npm test", "# npm test"),
        ],
    );
}

#[test]
fn every_command_of_the_line_has_to_be_allowed() {
    allows(
        POSIX,
        &[
            ("npm test, npm run lint", "npm run lint && npm test"),
            ("npm test, tail", "npm test 2>&1 | tail -n 20"),
            ("npm test, cd", "cd app && npm test"),
            ("npm test, npm run lint", "npm test\nnpm run lint"),
            ("npm test, cd", "(cd app; npm test)"),
            ("npm test, cd", "{ cd app; npm test; }"),
            ("npm test, date", "npm test \"$(date +%s)\""),
            ("npm test, date", "npm test `date`"),
            ("diff, sort", "diff <(sort a) <(sort b)"),
        ],
        &[
            ("npm test", "npm test && rm -rf x"),
            ("npm test", "npm test; rm -rf x"),
            ("npm test", "npm test & rm -rf x"),
            ("npm test", "npm test | sh"),
            ("npm test", "npm test || curl a.b"),
            ("npm test", "npm test\nrm -rf x"),
            ("npm test", "cd app && npm test"),
            ("npm test", "npm test $(rm -rf x)"),
            ("npm test", "npm test \"$(rm -rf x)\""),
            ("npm test", "npm test `rm -rf x`"),
            ("npm test", "npm test \"${X:-`rm -rf x`}\""),
            ("npm test", "npm test <(rm -rf x)"),
            ("npm test", "npm test > >(rm -rf x)"),
            ("cat", "cat <<EOF\n$(rm -rf x)\nEOF"),
            ("cat", "cat <<EOF\nEOF\nrm -rf x"),
            ("cat", "cat <<'EOF' ; rm -rf x\ntext\nEOF"),
            ("cat", "cat <<EOF\nEO\\\nF\nrm -rf x\nEOF"),
            ("echo", "echo \"${x:-'}\"; rm -rf x; echo \"'}\""),
            ("echo, date", "echo \"`date \\\"a #\\\"; rm -rf x`\""),
        ],
    );
}

#[test]
fn what_cannot_be_taken_apart_is_never_allowed() {
    allows(
        POSIX,
        &[],
        &[
            // A quote, a bracket or the line ends in the middle.
            ("*", "npm test 'abc"),
            ("*", "npm test \"abc"),
            ("*", "npm test $(date"),
            ("*", "npm test `date"),
            ("*", "npm test \\"),
            ("*", "npm test &&"),
            ("*", "npm test |"),
            ("*", "npm test && ; ls"),
            ("*", "(npm test"),
            ("*", "npm test)"),
            ("*", "cat <<EOF\nabc"),
            ("*", "cat <<EOF"),
            ("*", "npm test >"),
            // A program that something else names.
            ("*", "$CMD test"),
            ("*", "\"$CMD\" test"),
            ("*", "${CMD} test"),
            ("*", "$(which npm) test"),
            ("*", "`which npm` test"),
            ("*", "/usr/bin/n?m test"),
            ("*", "{npm,test}"),
            ("*", "~/bin/npm test"),
            // The rule's own words have to be there as they are.
            ("npm test", "npm $X"),
            ("npm test", "npm t*st"),
            // Output into a file.
            ("*", "npm test > log.txt"),
            ("*", "npm test >> log.txt"),
            ("*", "npm test >| log.txt"),
            ("*", "npm test &> log.txt"),
            ("*", "npm test >& log.txt"),
            ("*", "npm test 2> $LOG"),
            ("*", "npm test <> file"),
            ("*", "npm test > /dev/null.txt"),
            ("*", "(npm test) > log.txt"),
            ("*", "> log.txt"),
            ("*", "npm test < /dev/tcp/a.b/80"),
            // Variables that are set.
            ("*", "CI=1 npm test"),
            ("*", "PATH=.; npm test"),
            ("*", "PATH+=:. npm test"),
            ("*", "a[0]=1 npm test"),
            ("*", "args=(a b); npm test"),
            ("*", "env CI=1 npm test"),
            ("*", "npm test ${X:=1}"),
            // Loops, choices, functions, arithmetic and conditions.
            ("*", "for f in a b; do npm test; done"),
            ("*", "while npm test; do ls; done"),
            ("*", "if npm test; then ls; fi"),
            ("*", "case x in x) npm test;; esac"),
            ("*", "npm() { ls; }; npm test"),
            ("*", "function npm { ls; }"),
            ("*", "[[ -d x ]] && npm test"),
            ("*", "((x=1)); npm test"),
            ("*", "npm test $((1+1))"),
            ("*", "npm test ${ date; }"),
            ("*", "npm test ${X@P}"),
            ("*", "np\u{1}m test"),
        ],
    );
}

#[test]
fn a_carrier_and_what_it_runs_both_have_to_be_allowed() {
    allows(
        POSIX,
        &[
            ("sudo, systemctl restart", "sudo systemctl restart nginx"),
            ("sudo, systemctl restart", "sudo -u app systemctl restart nginx"),
            ("sudo systemctl restart", "sudo systemctl restart nginx"),
            ("timeout, npm test", "timeout 60 npm test"),
            ("timeout 60 npm test", "timeout 60 npm test -- a"),
            ("sudo timeout 60 npm test", "sudo timeout 60 npm test"),
            ("bash, npm test, cd", "bash -lc 'cd app && npm test'"),
            ("bash -c 'cd app && npm test'", "bash -c 'cd app && npm test'"),
            ("bash, npm test", "bash -c \"bash -c 'npm test'\""),
            ("bash", "bash scripts/check.sh"),
            ("ls, xargs, wc", "ls | xargs wc -l"),
            ("ls, xargs wc", "ls | xargs wc -l"),
            ("ls, xargs, wc", "ls | xargs -I{} wc -l {}"),
            ("find", "find . -name x"),
            ("find, wc", "find . -name x -exec wc -l {} +"),
            ("find . -name * -exec wc", "find . -name x -exec wc -l {} +"),
            ("eval, npm test", "eval 'npm test'"),
            ("command", "command -v npm"),
        ],
        &[
            ("sudo", "sudo systemctl restart nginx"),
            ("systemctl restart", "sudo systemctl restart nginx"),
            ("sudo systemctl restart", "sudo systemctl stop nginx"),
            ("sudo", "sudo rm -rf x"),
            ("sudo, rm", "sudo --unknown rm x"),
            ("sudo, rm", "sudo $OPTIONS rm x"),
            ("npm test", "timeout 60 npm test"),
            ("timeout", "timeout 60 npm test"),
            ("sudo timeout", "sudo timeout 60 npm test"),
            ("bash", "bash -c 'npm test'"),
            ("bash -c", "bash -c 'npm test'"),
            ("bash, npm test", "bash -c 'npm test && rm -rf x'"),
            ("bash, npm test", "bash -c \"$CMD\""),
            ("bash", "bash $SCRIPT"),
            ("bash, npm test", "bash $OPTIONS -c 'npm test'"),
            ("bash, npm test", "bash -c \"npm test $(rm -rf x)\""),
            // A `*` in the text of a shell would let anything through behind it.
            ("bash -c 'npm test*'", "bash -c 'npm test && rm -rf x'"),
            ("bash -c *", "bash -c 'rm -rf x'"),
            ("bash -c 'CI=1 npm test'", "bash -c 'CI=1 npm test'"),
            ("bash, echo", "echo 'npm test' | bash"),
            ("bash", "bash <<EOF\nls\nEOF"),
            ("bash", "bash < script.sh"),
            ("ls, xargs", "ls | xargs rm"),
            ("ls, xargs, bash", "ls | xargs bash -c"),
            ("ls, xargs, sudo", "ls | xargs sudo"),
            ("ls, xargs, wc", "ls | xargs -I{} {} -l"),
            ("ls, xargs, bash, wc", "ls | xargs -I{} bash -c 'wc {}'"),
            ("find", "find . -exec rm {} +"),
            ("find", "find . -exec wc {} \\; -exec rm {} \\;"),
            ("find", "find . -fprint list.txt"),
            ("eval", "eval 'rm -rf x'"),
            ("*", "ls | parallel wc"),
            ("*", "strace ls"),
            ("*", "fish -c ls"),
            ("*", "trap 'ls' EXIT"),
        ],
    );
}

#[test]
fn powershell_lines_are_allowed_when_every_command_is_plain() {
    allows(
        POWERSHELL,
        &[
            ("npm test", "npm test"),
            ("npm test", "NPM.cmd test"),
            ("npm test", "& npm test"),
            ("git status", "& 'C:\\Program Files\\Git\\cmd\\git.exe' status"),
            ("npm test, npm run lint", "npm test; npm run lint"),
            ("npm test, Select-Object", "npm test 2>&1 | select -Last 20"),
            ("npm test", "npm test 2>$null"),
            ("npm test", "npm test *> $null"),
            ("npm test", "npm test 2>/dev/null"),
            ("npm test", "npm test -- $name @args"),
            ("npm test", "npm test `\n  -- a"),
            ("npm test", "<# quick #> npm test # done"),
            ("Get-Content", "cat x.txt"),
            ("cat", "Get-Content x.txt"),
            ("Get-Content, Join-Path", "Get-Content (Join-Path a b)"),
            ("Get-Item -Path", "Get-Item -path x"),
            ("powershell, npm test", "powershell -NoProfile -Command \"npm test\""),
            ("cmd, npm test", "cmd /c \"npm test\""),
            ("python", "@'\nprint(1)\n'@ | python -"),
            ("npm test", "'y' | npm test; 'done'"),
        ],
        &[
            ("npm test", "npm test; rm x"),
            ("npm test", "npm test | iex"),
            ("npm test", "npm test $(rm x)"),
            ("npm test", "npm test (rm x)"),
            ("npm test", "npm test \"$(rm x)\""),
            ("*", "& $cmd test"),
            ("*", "$x = npm test"),
            ("*", "$env:PATH = '.'; npm test"),
            ("*", "npm test > log.txt"),
            ("*", "npm test 2>> log.txt"),
            ("*", "npm test; if ($LASTEXITCODE) { return }"),
            ("*", "[IO.File]::Delete('x')"),
            ("*", "(Get-Item x).Delete()"),
            ("*", "'npm test' | ForEach-Object { npm test }"),
            ("*", "& { npm test }"),
            ("*", "npm test --% %PATH%"),
            ("*", "npm test 'abc"),
            ("*", "npm test {"),
            ("*", "npm test @'\nabc"),
            ("*", "npm test \u{201c}abc"),
            ("npm test \u{2013}\u{2013}all", "npm test \u{2013}\u{2013}all"),
            ("*", "'a' + (rm x)"),
            ("*", "'abc'.ToUpper()"),
            ("bash", "'npm test' | bash"),
            ("git branch -d", "git branch -D x"),
            ("*", "Start-Process npm test"),
            ("*", "powershell -File x.ps1 -c 'x' > a"),
            ("cmd, npm test", "cmd /c \"npm test & del x\""),
            ("cmd, npm test", "cmd /c \"npm test %X%\""),
            ("npm test", "npm test $x.Run('rm y')"),
            ("npm test, Get-Item", "npm test (Get-Item x).Delete()"),
            ("powershell, echo", "powershell -c 'echo \"a; rm x\"'"),
            ("*", "cmd /c \"%X% test\""),
        ],
    );
    let encoded = format!("powershell -enc {}", encoded("npm test"));
    allows(POWERSHELL, &[], &[("*", &encoded)]);
}

// ---- what the page is told ----

#[test]
fn the_page_is_told_what_holds_of_each_command_and_what_the_agent_would_read() {
    let section = json!({
        "allow": ["npm test", "npm test && ls", 7],
        "deny": [{ "command": "git push --force", "message": "Push without --force." }, { "command": "'open" }, { "command": "-rf" }],
    });
    let answer = check("CI=1 npm test && npm test; sudo git push -f; ls > a.txt", &section, POSIX);
    assert_eq!(
        serde_json::to_value(answer).unwrap(),
        json!({
            "verdict": "forbidden",
            "parts": [
                { "text": "CI=1 npm test", "state": "unreadable", "why": "variables" },
                { "text": "npm test", "state": "allowed", "rule": "npm test" },
                { "text": "sudo git push -f", "state": "neither" },
                { "text": "git push -f", "state": "forbidden", "rule": "git push --force" },
                { "text": "ls > a.txt", "state": "unreadable", "why": "output" },
            ],
            "text": "Error: this command is forbidden by the user's command permissions and was not run.\n\
                     Forbidden: git push -f (rule: git push --force)\n\
                     Message from the user: Push without --force.\n\
                     Do not run it in another form. Follow the user's message; if it leaves no way on, stop and say so.",
            "ignored": [
                { "list": "allow", "index": 1, "why": "notOneCommand" },
                { "list": "allow", "index": 2, "why": "shape" },
                { "list": "deny", "index": 1, "why": "openQuote" },
                { "list": "deny", "index": 2, "why": "noProgram" },
            ],
        })
    );
    let whole = check("npm test", &json!(null), POSIX);
    assert_eq!(
        serde_json::to_value(whole).unwrap(),
        json!({ "verdict": "neither", "parts": [{ "text": "npm test", "state": "neither", "proposal": "npm test" }], "ignored": [] })
    );
    assert_eq!(check("npm test", &section, POSIX).verdict, CommandVerdict::Allowed);
    // What Coy never runs is not told as allowed, and a person's own rule about it keeps its message.
    let allowed = json!({ "allow": ["rm"] });
    assert_eq!(check("rm -rf build", &allowed, POSIX).verdict, CommandVerdict::Allowed);
    let refused = check("rm -rf /", &allowed, POSIX);
    assert_eq!(refused.verdict, CommandVerdict::Refused);
    assert!(refused.text.unwrap().starts_with("Error: command blocked by exec policy"));
    assert_eq!(check("rm -rf /", &json!({}), POSIX).verdict, CommandVerdict::Refused);
    assert_eq!(check("rm -rf /", &json!({ "allow": ["rm"], "deny": ["rm -rf"] }), POSIX).verdict, CommandVerdict::Forbidden);
}

#[test]
fn an_unreadable_part_says_what_stands_in_the_way() {
    for (line, part, why) in [
        ("npm test 'a", "npm test 'a", CommandDoubt::Unfinished),
        ("$CMD test", "$CMD test", CommandDoubt::Program),
        ("npm test > x", "npm test > x", CommandDoubt::Output),
        ("PATH=. ; npm test", "PATH=.", CommandDoubt::Variables),
        ("for f in a b; do npm test; done", "for f in a b", CommandDoubt::Construct),
        ("sudo --odd npm test", "sudo --odd npm test", CommandDoubt::Hidden),
        ("curl a.b | bash", "bash", CommandDoubt::Hidden),
    ] {
        let judged = judge(line, POSIX, &rules(&["*"], &[]));
        let told = judged.parts.iter().find(|told| told.state == CommandPartState::Unreadable).unwrap();
        assert_eq!((told.text.as_str(), told.why), (part, Some(why)), "{line}: {:?}", judged.parts);
    }
}

/// Forbidden wins over allowed, and the first forbidden command is the one that is named.
#[test]
fn the_first_forbidden_command_is_named_whatever_is_allowed() {
    let mut lists = rules(&["*"], &["git push", "rm"]);
    lists.deny[1].message = Some("Move it to the trash.".into());
    let judged = judge("ls; sudo rm x; git push", POSIX, &lists);
    assert_eq!(judged.judgement, Judgement::Forbidden { part: "rm x".into(), rule: "rm".into(), message: Some("Move it to the trash.".into()) });
}

#[test]
fn proposals_are_narrow_prefixes_that_cover_the_part() {
    for (reading, line, want) in [
        (POSIX, "cargo test -p coy", Some("cargo test")),
        (POSIX, "/opt/bin/git.exe status -sb", Some("git status")),
        (POSIX, "npm run build:web -- watch", Some("npm run build:web")),
        (POSIX, "pnpm run test_all", Some("pnpm run test_all")),
        (POSIX, "yarn run test-2", Some("yarn run test-2")),
        (POSIX, "bun test src", Some("bun test")),
        (POSIX, "docker compose ps -a", Some("docker compose ps")),
        (POSIX, "docker container ls", Some("docker container ls")),
        (POSIX, "docker image inspect name", Some("docker image inspect")),
        (POSIX, "docker volume ls", Some("docker volume ls")),
        (POSIX, "docker network ls", Some("docker network ls")),
        (POSIX, "kubectl get pod", Some("kubectl get")),
        (POSIX, "gh issue list", Some("gh issue list")),
        (POSIX, "go test ./...", Some("go test")),
        (POSIX, "dotnet build app", Some("dotnet build")),
        (POSIX, "pip list", Some("pip list")),
        (POSIX, "uv pip list", Some("uv pip list")),
        (POSIX, "uv tool list", Some("uv tool list")),
        (POSIX, "systemctl status my.service", Some("systemctl status")),
        (POSIX, "brew info foo", Some("brew info")),
        (POSIX, "apt list", Some("apt list")),
        (POSIX, "rustup show", Some("rustup show")),
        (POSIX, "make check foo", Some("make check")),
        (POSIX, "just lint", Some("just lint")),
        (POSIX, "deno test", Some("deno test")),
        (POSIX, "poetry show", Some("poetry show")),
        (POSIX, "terraform plan", Some("terraform plan")),
        (POSIX, "helm list", Some("helm list")),
        (POSIX, "ls -la src", Some("ls")),
        (POSIX, "rg needle src", Some("rg")),
        (POSIX, "git -C app status", None),
        (POSIX, "git $COMMAND", None),
        (POSIX, "git status > out", None),
        (POSIX, "git status 'open", None),
        (POSIX, "npm run 123", None),
        (POSIX, "npm run path/to/file", None),
        (POSIX, "npm run file.js", None),
        (POSIX, "npm run https://example.org", None),
        (POSIX, "bash -c 'ls'", None),
        (POSIX, "env ls", None),
        (POSIX, "sudo ls", None),
        (POSIX, "timeout 5 ls", None),
        (POSIX, "find .", None),
        (POSIX, "ssh host", None),
        (POSIX, "python3 script.py", None),
        (POSIX, "node x.js", None),
        (POSIX, "deno run x", None),
        (POSIX, "bun run build", None),
        (POSIX, "rm file", None),
        (POSIX, "curl url", None),
        (POSIX, "git push origin", None),
        (POSIX, "git reset --hard", None),
        (POSIX, "git clean", None),
        (POSIX, "gh pr list", None),
        (POSIX, "gh api user", None),
        (POSIX, "docker run test", None),
        (POSIX, "docker container exec test", None),
        (POSIX, "kubectl delete pods", None),
        (POSIX, "terraform destroy", None),
        (POSIX, "cargo publish", None),
        (POSIX, "npm publish", None),
        (POWERSHELL, "Get-ChildItem -Force", Some("Get-ChildItem")),
        (POWERSHELL, "gci .", Some("Get-ChildItem")),
        (POWERSHELL, "ls .", Some("Get-ChildItem")),
        (POWERSHELL, "Get-Content file", Some("Get-Content")),
        (POWERSHELL, "winget list", Some("winget list")),
        (POWERSHELL, r"C:\Tools\git.exe status", Some("git status")),
        (POWERSHELL, "npm.cmd run build", Some("npm run build")),
        (POWERSHELL, "Remove-Item file", None),
        (POWERSHELL, "ri file", None),
        (POWERSHELL, "iwr url", None),
        (POWERSHELL, "pwsh -Command ls", None),
        (POWERSHELL, "cmd /c dir", None),
        (POWERSHELL, "GIT.EXE PUSH", None),
    ] {
        let judged = judge(line, reading, &rules(&[], &[]));
        assert_eq!(judged.parts[0].proposal.as_deref(), want, "{line}: {:?}", judged.parts);
        if let Some(rule) = want {
            let allowed = judge(line, reading, &rules(&[rule], &[]));
            assert_eq!(allowed.judgement, Judgement::Allowed, "{line}");
            assert!(allowed.parts[0].proposal.is_none());
            assert!(judge(line, reading, &rules(&[], &[rule])).parts[0].proposal.is_none());
        }
    }
}
