//! The command lines of this crate's binaries, as pure parsers (vigil-ipc's
//! flag reader: unknown flags are refused). vigil-supervisor
//! tests/plan_args.rs runs every plan's arguments through them.

/// `room-node --commands FILE [--ns DIR]`
pub mod room_node {
    use std::path::PathBuf;
    use vigil_nodes::cli::{Flags, NS};

    #[derive(Clone, Debug, PartialEq)]
    pub struct Args {
        /// The command gate's state file (the product image: /data/vigil/room/commands.json).
        pub commands: PathBuf,
        pub ns: Option<PathBuf>,
    }

    pub fn parse(args: &[String]) -> Result<Args, String> {
        let f = Flags::parse(args, &["--commands", NS], &[])?;
        let commands = f
            .need_path("--commands")
            .map_err(|_| "--commands FILE is required (the product image: /data/vigil/room/commands.json)".to_string())?;
        Ok(Args { commands, ns: f.ns() })
    }
}

/// `ecall-modem --serial DEVICE [--ns DIR]`
pub mod ecall_modem {
    use std::path::PathBuf;
    use vigil_nodes::cli::{Flags, NS};

    #[derive(Clone, Debug, PartialEq)]
    pub struct Args {
        /// The receiver LaunchPad's UART (the product image: /dev/ser3).
        pub serial: PathBuf,
        pub ns: Option<PathBuf>,
    }

    pub fn parse(args: &[String]) -> Result<Args, String> {
        let f = Flags::parse(args, &["--serial", NS], &[])?;
        let serial = f.need_path("--serial").map_err(|_| "--serial DEVICE is required (the product image: /dev/ser3)".to_string())?;
        Ok(Args { serial, ns: f.ns() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn each_binary_needs_its_file_and_refuses_other_flags() {
        assert_eq!(
            room_node::parse(&a(&["--commands", "/data/vigil/room/commands.json", "--ns", "/tmp/n"])),
            Ok(room_node::Args { commands: "/data/vigil/room/commands.json".into(), ns: Some("/tmp/n".into()) })
        );
        assert!(room_node::parse(&a(&[])).unwrap_err().contains("--commands FILE is required"));
        assert!(room_node::parse(&a(&["--command", "/x"])).unwrap_err().contains("unknown flag --command"));
        assert_eq!(ecall_modem::parse(&a(&["--serial", "/dev/ser3"])), Ok(ecall_modem::Args { serial: "/dev/ser3".into(), ns: None }));
        assert!(ecall_modem::parse(&a(&[])).unwrap_err().contains("--serial DEVICE is required"));
        assert!(ecall_modem::parse(&a(&["--serial", "/dev/ser3", "--baud", "115200"])).is_err());
    }
}
