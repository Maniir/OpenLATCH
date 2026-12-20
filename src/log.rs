//! Console output, kept for the macro's `.log` file.

pub struct Log {
    pub verbose: u32,
    text: String,
    /// Warnings printed so far.
    pub warnings: u32,
}

impl Log {
    pub fn new(verbose: u32) -> Log {
        Log { verbose, text: String::new(), warnings: 0 }
    }

    pub fn print(&mut self, line: &str) {
        println!("{line}");
        self.keep(line);
    }

    /// Printed with `-v` (level 1) or `-v -v` (level 2); always in the log.
    pub fn info(&mut self, level: u32, line: &str) {
        if self.verbose >= level {
            println!("{line}");
        }
        self.keep(line);
    }

    pub fn warning(&mut self, line: &str) {
        self.warnings += 1;
        eprintln!("WARNING: {line}");
        self.keep(&format!("WARNING: {line}"));
    }

    pub fn error(&mut self, line: &str) {
        eprintln!("ERROR: {line}");
        self.keep(&format!("ERROR: {line}"));
    }

    fn keep(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}
