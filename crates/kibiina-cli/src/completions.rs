//! `kibiina completions bash|zsh|fish`: tab completion for the command names
//! and options. Made from the same list `help` prints, so it cannot drift.

const OPTIONS: &[&str] = &[
    "--home",
    "--folder",
    "--label",
    "--card",
    "--from",
    "--store-hint",
    "--role",
    "--kinds",
    "--prune",
    "--name",
    "--every",
    "--out",
    "--sqlite",
    "--version",
];

fn names() -> Vec<&'static str> {
    let mut v: Vec<&str> = crate::COMMANDS.iter().map(|(n, _, _)| *n).collect();
    v.push("help");
    v
}

pub fn script(shell: &str) -> Result<String, String> {
    let cmds = names().join(" ");
    let opts = OPTIONS.join(" ");
    match shell {
        "bash" => Ok(format!(
            r#"# kibiina tab completion for bash. Use it with:
#   kibiina completions bash > ~/.kibiina-completion.bash
#   echo 'source ~/.kibiina-completion.bash' >> ~/.bashrc
_kibiina() {{
  local cur="${{COMP_WORDS[COMP_CWORD]}}"
  if [ "$COMP_CWORD" -eq 1 ]; then
    COMPREPLY=( $(compgen -W "{cmds}" -- "$cur") )
  elif [[ "$cur" == -* ]]; then
    COMPREPLY=( $(compgen -W "{opts}" -- "$cur") )
  else
    COMPREPLY=( $(compgen -f -- "$cur") )
  fi
}}
complete -o default -F _kibiina kibiina
"#
        )),
        "zsh" => Ok(format!(
            r#"#compdef kibiina
# kibiina tab completion for zsh. Use it with:
#   mkdir -p ~/.zfunc && kibiina completions zsh > ~/.zfunc/_kibiina
#   then add to ~/.zshrc (before compinit):  fpath=(~/.zfunc $fpath)
_kibiina() {{
  if (( CURRENT == 2 )); then
    compadd -- {cmds}
  elif [[ "$words[CURRENT]" == -* ]]; then
    compadd -- {opts}
  else
    _files
  fi
}}
_kibiina "$@"
"#
        )),
        "fish" => {
            let mut s = String::from(
                "# kibiina tab completion for fish. Use it with:\n#   kibiina completions fish > ~/.config/fish/completions/kibiina.fish\n",
            );
            s.push_str("complete -c kibiina -f\n");
            for (n, what, _) in crate::COMMANDS {
                let what = what.replace('\'', "");
                s.push_str(&format!(
                    "complete -c kibiina -n '__fish_use_subcommand' -a {n} -d '{what}'\n"
                ));
            }
            for o in OPTIONS {
                s.push_str(&format!("complete -c kibiina -l {}\n", &o[2..]));
            }
            Ok(s)
        }
        _ => Err("say which shell: kibiina completions bash, zsh or fish".into()),
    }
}

pub fn print(shell: Option<&str>) -> Result<(), String> {
    print!("{}", script(shell.unwrap_or(""))?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_offered_in_every_shell() {
        for shell in ["bash", "zsh", "fish"] {
            let s = script(shell).unwrap();
            for (name, _, _) in crate::COMMANDS {
                assert!(s.contains(name), "{shell} misses {name}");
            }
        }
        assert!(script("tcsh").is_err());
    }
}
