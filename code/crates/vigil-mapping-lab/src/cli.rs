//! Command-line flags for the lab's bins: `--name VALUE` pairs.

/// The value after `name` in `args`, if any.
pub fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

/// The value after `name` in `args`; an error naming the flag when it is missing.
pub fn need<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    arg(args, name).ok_or_else(|| format!("{name} is required (see the file's usage)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_their_values() {
        let args: Vec<String> = ["bin", "--map", "a.pgm", "--res", "0.05", "--last"].iter().map(|s| s.to_string()).collect();
        assert_eq!(arg(&args, "--map"), Some("a.pgm"));
        assert_eq!(arg(&args, "--last"), None, "a flag with no value after it");
        assert_eq!(need(&args, "--res"), Ok("0.05"));
        assert_eq!(need(&args, "--json"), Err("--json is required (see the file's usage)".to_string()));
    }
}
