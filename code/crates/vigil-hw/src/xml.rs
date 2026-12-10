//! Tiny XML builder with escaping, enough for URDF and MJCF.

pub struct Xml {
    out: String,
    depth: usize,
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn v3(v: [f64; 3]) -> String {
    format!("{:.5} {:.5} {:.5}", v[0], v[1], v[2])
}

impl Xml {
    pub fn new() -> Self {
        Xml {
            out: String::from("<?xml version=\"1.0\"?>\n"),
            depth: 0,
        }
    }

    fn attrs(attrs: &[(&str, String)]) -> String {
        attrs
            .iter()
            .map(|(k, v)| format!(" {k}=\"{}\"", esc(v)))
            .collect()
    }

    pub fn open(&mut self, tag: &str, attrs: &[(&str, String)]) -> &mut Self {
        self.out.push_str(&format!(
            "{}<{tag}{}>\n",
            "  ".repeat(self.depth),
            Self::attrs(attrs)
        ));
        self.depth += 1;
        self
    }

    pub fn close(&mut self, tag: &str) -> &mut Self {
        self.depth -= 1;
        self.out
            .push_str(&format!("{}</{tag}>\n", "  ".repeat(self.depth)));
        self
    }

    pub fn leaf(&mut self, tag: &str, attrs: &[(&str, String)]) -> &mut Self {
        self.out.push_str(&format!(
            "{}<{tag}{}/>\n",
            "  ".repeat(self.depth),
            Self::attrs(attrs)
        ));
        self
    }

    pub fn comment(&mut self, text: &str) -> &mut Self {
        self.out.push_str(&format!(
            "{}<!-- {} -->\n",
            "  ".repeat(self.depth),
            text.replace("--", "-")
        ));
        self
    }

    pub fn finish(self) -> String {
        assert_eq!(self.depth, 0, "unbalanced XML");
        self.out
    }

    /// Elements to splice into a document at nesting `depth` (no header).
    pub fn fragment(depth: usize) -> Self {
        Xml { out: String::new(), depth }
    }

    /// A fragment's text; its elements must be closed.
    pub fn into_string(self) -> String {
        self.out
    }
}
