//! The `:` commands of a prompt, over a [`Repl`] that knows none of them.
//!
//! An input that starts with `:` is a command, and any other is code, which
//! goes to the REPL. An input that starts with `::` is code too, as a name of
//! C++ can start with it.

use std::io::{self, Write};
use std::time::Duration;

/// What the shell asks of a language.
///
/// A cursor is a byte offset into `input`, always at the boundary of a
/// character and never past the end.
pub trait Repl {
    /// Runs an input.
    fn run(&mut self, input: &str) -> Outcome;

    /// The type of an expression, which does not run.
    fn type_of(&mut self, expression: &str) -> Result<String, Refused>;

    /// What the Enter key does.
    fn enter(&mut self, input: &str, cursor: usize) -> Enter;

    /// What the Tab key does.
    fn complete(&mut self, input: &str, cursor: usize) -> Completion;
}

/// The REPL refused an input, and has already shown why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// How an input ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It ran, in this time.
    Ran(Duration),
    /// It was refused, or stopped. The REPL has already shown why.
    Failed,
    /// The session is over, with an exit code.
    Exit(i32),
}

/// What the Enter key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    /// Runs the input.
    Run,
    /// Opens a line indented by this many spaces.
    Open(usize),
}

/// What the Tab key does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    /// Nothing.
    Nothing,
    /// Offers `names`, each to take the place of the text from `start` to the
    /// cursor.
    Candidates {
        /// Where the word being completed starts.
        start: usize,
        /// The words it can become.
        names: Vec<String>,
    },
    /// Writes this many spaces.
    Indent(usize),
}

/// What the shell did with an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// It ran.
    Ok,
    /// It failed, and the reason was shown.
    Error,
    /// The session is over, with this exit code.
    Quit(i32),
}

impl From<Outcome> for Status {
    fn from(outcome: Outcome) -> Status {
        match outcome {
            Outcome::Ran(_) => Status::Ok,
            Outcome::Failed => Status::Error,
            Outcome::Exit(code) => Status::Quit(code),
        }
    }
}

/// What a command takes after its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    /// Nothing.
    None,
    /// An optional word, which the help shows exactly as it stands here, such
    /// as `[light|dark]`.
    Word(&'static str),
    /// Code of the language, required. The keys Enter and Tab work in it as
    /// they do in an input.
    Code,
}

/// Runs a command, with the REPL, what followed the name, and the text that the
/// command shows, to which it adds. An `Err` is what to tell the user when the
/// command refuses.
pub type Action<R> = Box<dyn FnMut(&mut R, &str, &mut String) -> Result<Outcome, String>>;

/// A command that a language registers with [`Shell::add`].
pub struct Command<R> {
    /// The name, with its `:`.
    pub name: &'static str,
    /// What follows the name.
    pub arg: Arg,
    /// The line of `:help`.
    pub help: &'static str,
    /// What it does.
    pub action: Action<R>,
}

/// `:time`, which runs code and shows how long it took.
pub fn time<R: Repl>() -> Command<R> {
    Command {
        name: ":time",
        arg: Arg::Code,
        help: "Run an input and show how long it took",
        action: Box::new(|repl, code, out| {
            let outcome = repl.run(code);
            if let Outcome::Ran(elapsed) = outcome {
                *out += &format!("Time: {}\n", format_duration(elapsed));
            }
            Ok(outcome)
        }),
    }
}

fn quit<R: Repl>() -> Command<R> {
    Command {
        name: ":quit",
        arg: Arg::None,
        help: "Exit the REPL",
        action: Box::new(|_, _, _| Ok(Outcome::Exit(0))),
    }
}

fn type_<R: Repl>() -> Command<R> {
    Command {
        name: ":type",
        arg: Arg::Code,
        help: "Show the type of an expression without running it",
        action: Box::new(|repl, code, out| {
            Ok(match repl.type_of(code) {
                Ok(type_) => {
                    *out += &format!("{type_}\n");
                    Outcome::Ran(Duration::ZERO)
                }
                Err(Refused) => Outcome::Failed,
            })
        }),
    }
}

/// The commands of a prompt over the REPL `R`.
pub struct Shell<R> {
    repl: R,
    commands: Vec<Entry<R>>,
}

struct Entry<R> {
    name: &'static str,
    arg: Arg,
    help: &'static str,
    run: Run<R>,
}

enum Run<R> {
    /// It needs the list of the commands, which an action does not see.
    Help,
    Action(Action<R>),
}

impl<R: Repl> Shell<R> {
    /// A shell with `:help`, `:quit` and `:type`.
    pub fn new(repl: R) -> Shell<R> {
        let mut shell = Shell {
            repl,
            commands: vec![Entry {
                name: ":help",
                arg: Arg::None,
                help: "Show this help",
                run: Run::Help,
            }],
        };
        shell.add(quit());
        shell.add(type_());
        shell
    }

    /// Registers a command of the language.
    ///
    /// # Panics
    ///
    /// If the name does not start with one `:`, has a space, or is taken.
    pub fn add(&mut self, command: Command<R>) {
        let Command {
            name,
            arg,
            help,
            action,
        } = command;
        assert!(
            split(name).is_some_and(|parts| parts.name == name),
            "{name:?} is not the name of a command"
        );
        assert!(
            self.commands.iter().all(|c| c.name != name),
            "two commands are called {name}"
        );
        self.commands.push(Entry {
            name,
            arg,
            help,
            run: Run::Action(action),
        });
    }

    /// The name of each command and what it takes, for a line editor to
    /// highlight.
    pub fn commands(&self) -> impl Iterator<Item = (&'static str, Arg)> {
        self.commands.iter().map(|c| (c.name, c.arg))
    }

    /// Runs an input, which is code or a command. What a command shows goes to
    /// `out`, and why it was refused to `err`. The output of the code does not
    /// pass by here. An `Err` is a stream that can not be written.
    pub fn run(
        &mut self,
        input: &str,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<Status> {
        if input.trim().is_empty() {
            return Ok(Status::Ok);
        }
        let Some(Parts { name, code, .. }) = split(input) else {
            return Ok(self.repl.run(input).into());
        };
        let arg = code.trim_end();
        let Some(command) = self.commands.iter_mut().find(|c| c.name == name) else {
            writeln!(
                err,
                "Unknown command {name}. Type :help to see the commands."
            )?;
            return Ok(Status::Error);
        };
        match (command.arg, arg.is_empty()) {
            (Arg::None, false) => {
                writeln!(err, "The {name} command takes nothing after it.")?;
                return Ok(Status::Error);
            }
            (Arg::Code, true) => {
                writeln!(err, "The {name} command takes an expression.")?;
                return Ok(Status::Error);
            }
            _ => {}
        }
        match &mut command.run {
            Run::Help => {
                self.help(out)?;
                Ok(Status::Ok)
            }
            Run::Action(action) => {
                let mut shown = String::new();
                let result = action(&mut self.repl, arg, &mut shown);
                out.write_all(shown.as_bytes())?;
                match result {
                    Ok(outcome) => Ok(outcome.into()),
                    Err(message) => {
                        writeln!(err, "{message}")?;
                        Ok(Status::Error)
                    }
                }
            }
        }
    }

    fn help(&self, out: &mut dyn Write) -> io::Result<()> {
        let usages: Vec<String> = self.commands.iter().map(Entry::usage).collect();
        let width = usages.iter().map(String::len).max().unwrap_or(0);
        writeln!(out, "Commands:")?;
        for (usage, command) in usages.iter().zip(&self.commands) {
            writeln!(out, "  {usage:<width$}  {}", command.help)?;
        }
        Ok(())
    }

    /// What the Enter key does with the input as it stands. The REPL answers
    /// for its code, also for the code of a command, and any other command
    /// runs.
    pub fn enter(&mut self, input: &str, cursor: usize) -> Enter {
        let cursor = boundary(input, cursor);
        let Some(parts) = split(input) else {
            return self.repl.enter(input, cursor);
        };
        if parts.code.trim().is_empty() || !self.takes_code(parts.name) {
            return Enter::Run;
        }
        // A cursor before the code is not in it. Enter there does what it does
        // at the end.
        let cursor = cursor.checked_sub(parts.code_start);
        self.repl
            .enter(parts.code, cursor.unwrap_or(parts.code.len()))
    }

    /// What the Tab key does with the input as it stands: it completes the
    /// name of a command, and the REPL completes its code, also the code of a
    /// command. A command that takes something comes with the space that goes
    /// after it.
    pub fn complete(&mut self, input: &str, cursor: usize) -> Completion {
        let cursor = boundary(input, cursor);
        let Some(parts) = split(input) else {
            return self.repl.complete(input, cursor);
        };
        let name_start = parts.name_start;
        if (name_start + 1..=name_start + parts.name.len()).contains(&cursor) {
            let mut names: Vec<String> = self
                .commands
                .iter()
                .filter(|c| c.name.starts_with(&input[name_start..cursor]))
                .map(|c| match c.arg {
                    Arg::None => c.name.to_string(),
                    Arg::Word(_) | Arg::Code => format!("{} ", c.name),
                })
                .collect();
            names.sort();
            return if names.is_empty() {
                Completion::Nothing
            } else {
                Completion::Candidates {
                    start: name_start,
                    names,
                }
            };
        }
        match cursor.checked_sub(parts.code_start) {
            Some(cursor) if self.takes_code(parts.name) => {
                match self.repl.complete(parts.code, cursor) {
                    Completion::Candidates { start, names } => Completion::Candidates {
                        start: start + parts.code_start,
                        names,
                    },
                    other => other,
                }
            }
            _ => Completion::Nothing,
        }
    }

    fn takes_code(&self, name: &str) -> bool {
        self.commands
            .iter()
            .any(|c| c.name == name && c.arg == Arg::Code)
    }
}

impl<R> Entry<R> {
    fn usage(&self) -> String {
        match self.arg {
            Arg::None => self.name.to_string(),
            Arg::Word(word) => format!("{} {word}", self.name),
            Arg::Code => format!("{} <expr>", self.name),
        }
    }
}

/// An input that is a command. The offsets are into the input.
struct Parts<'a> {
    name: &'a str,
    name_start: usize,
    /// What follows the name and its spaces, up to the end of the input.
    code: &'a str,
    code_start: usize,
}

/// The parts of a command, or none for code.
fn split(input: &str) -> Option<Parts<'_>> {
    let trimmed = input.trim_start();
    if !trimmed.starts_with(':') || trimmed.starts_with("::") {
        return None;
    }
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let (name, rest) = trimmed.split_at(end);
    let code = rest.trim_start();
    Some(Parts {
        name,
        name_start: input.len() - trimmed.len(),
        code,
        code_start: input.len() - code.len(),
    })
}

/// The boundary of a character at `cursor` or before it.
fn boundary(input: &str, cursor: usize) -> usize {
    input.floor_char_boundary(cursor)
}

/// The text of a time, such as `5 ms`, for a command of the language that shows
/// one.
pub fn format_duration(elapsed: Duration) -> String {
    if elapsed.as_secs() > 0 {
        format!("{:.2} s", elapsed.as_secs_f64())
    } else if elapsed.as_millis() > 0 {
        format!("{} ms", elapsed.as_millis())
    } else if elapsed.as_micros() > 0 {
        format!("{} µs", elapsed.as_micros())
    } else {
        format!("{} ns", elapsed.as_nanos())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A REPL that keeps what it was asked, and answers with fixed values.
    #[derive(Default)]
    struct Fake {
        asked: Vec<String>,
    }

    impl Repl for Fake {
        fn run(&mut self, input: &str) -> Outcome {
            self.asked.push(format!("run {input:?}"));
            match input {
                "exit" => Outcome::Exit(3),
                "bad" => Outcome::Failed,
                _ => Outcome::Ran(Duration::from_millis(5)),
            }
        }

        fn type_of(&mut self, expression: &str) -> Result<String, Refused> {
            self.asked.push(format!("type {expression:?}"));
            if expression == "bad" {
                Err(Refused)
            } else {
                Ok("Int".to_string())
            }
        }

        fn enter(&mut self, input: &str, cursor: usize) -> Enter {
            self.asked.push(format!("enter {input:?} {cursor}"));
            Enter::Open(cursor)
        }

        fn complete(&mut self, input: &str, cursor: usize) -> Completion {
            self.asked.push(format!("complete {input:?} {cursor}"));
            if input == "  " {
                return Completion::Indent(4);
            }
            Completion::Candidates {
                start: cursor - 1,
                names: vec!["name".to_string()],
            }
        }
    }

    fn shell() -> Shell<Fake> {
        let mut shell = Shell::new(Fake::default());
        shell.add(time());
        shell.add(Command {
            name: ":theme",
            arg: Arg::Word("[light|dark]"),
            help: "Show or switch the theme",
            action: Box::new(|_, word, out| {
                if word == "pink" {
                    return Err("Unknown theme: pink.".to_string());
                }
                *out += &format!("<{word}>");
                Ok(Outcome::Ran(Duration::ZERO))
            }),
        });
        shell
    }

    /// Runs `input` in a new shell: the status, the two streams, and what the
    /// REPL was asked.
    fn run(input: &str) -> (Status, String, String, Vec<String>) {
        let mut shell = shell();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = shell.run(input, &mut out, &mut err).unwrap();
        (
            status,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
            shell.repl.asked,
        )
    }

    fn asked(question: &str) -> Vec<String> {
        vec![question.to_string()]
    }

    /// Splits `marked` at the `|`, which is where the cursor is.
    fn at_cursor(marked: &str) -> (String, usize) {
        let (before, after) = marked.split_once('|').unwrap();
        (format!("{before}{after}"), before.len())
    }

    fn enter(marked: &str) -> (Enter, Vec<String>) {
        let (input, cursor) = at_cursor(marked);
        let mut shell = shell();
        (shell.enter(&input, cursor), shell.repl.asked)
    }

    fn complete(marked: &str) -> (Completion, Vec<String>) {
        let (input, cursor) = at_cursor(marked);
        let mut shell = shell();
        (shell.complete(&input, cursor), shell.repl.asked)
    }

    fn candidates(start: usize, names: &[&str]) -> Completion {
        Completion::Candidates {
            start,
            names: names.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn code_goes_to_the_repl_as_it_stands() {
        let none = String::new;
        assert_eq!(
            run(" 1 + 1\n"),
            (Status::Ok, none(), none(), asked(r#"run " 1 + 1\n""#))
        );
        assert_eq!(run("bad").0, Status::Error);
        assert_eq!(run("exit").0, Status::Quit(3));
        assert_eq!(run("::name").3, asked(r#"run "::name""#));
    }

    #[test]
    fn a_blank_input_runs_nothing() {
        for input in ["", " ", "\n\t "] {
            assert_eq!(
                run(input),
                (Status::Ok, String::new(), String::new(), vec![])
            );
        }
    }

    #[test]
    fn help_lists_every_command() {
        let (status, out, err, _) = run(":help");
        assert_eq!((status, err.as_str()), (Status::Ok, ""));
        let help = [
            "Commands:",
            "  :help                Show this help",
            "  :quit                Exit the REPL",
            "  :type <expr>         Show the type of an expression without running it",
            "  :time <expr>         Run an input and show how long it took",
            "  :theme [light|dark]  Show or switch the theme",
            "",
        ];
        assert_eq!(out, help.join("\n"));
    }

    #[test]
    fn quit_ends_the_session_with_0() {
        assert_eq!(run(" :quit ").0, Status::Quit(0));
    }

    #[test]
    fn type_shows_the_type() {
        assert_eq!(
            run(":type  1 + 1 "),
            (
                Status::Ok,
                "Int\n".to_string(),
                String::new(),
                asked(r#"type "1 + 1""#)
            )
        );
        let (status, out, err, _) = run(":type bad");
        assert_eq!((status, out + &err), (Status::Error, String::new()));
    }

    #[test]
    fn time_runs_the_code_and_ends_as_it_did() {
        assert_eq!(
            run(":time f()"),
            (
                Status::Ok,
                "Time: 5 ms\n".to_string(),
                String::new(),
                asked(r#"run "f()""#)
            )
        );
        let (status, out, ..) = run(":time bad");
        assert_eq!((status, out.as_str()), (Status::Error, ""));
        let (status, out, ..) = run(":time exit");
        assert_eq!((status, out.as_str()), (Status::Quit(3), ""));
    }

    #[test]
    fn a_word_goes_to_the_action() {
        assert_eq!(run(":theme").1, "<>");
        assert_eq!(run(":theme dark ").1, "<dark>");
    }

    #[test]
    fn a_refusal_goes_to_the_stream_of_errors() {
        for (input, message) in [
            (":theme pink", "Unknown theme: pink.\n"),
            (
                ":typ x",
                "Unknown command :typ. Type :help to see the commands.\n",
            ),
            (":", "Unknown command :. Type :help to see the commands.\n"),
            (":quit now", "The :quit command takes nothing after it.\n"),
            (":type", "The :type command takes an expression.\n"),
            (":time ", "The :time command takes an expression.\n"),
        ] {
            assert_eq!(
                run(input),
                (Status::Error, String::new(), message.to_string(), vec![]),
                "{input:?}"
            );
        }
    }

    #[test]
    fn a_stream_that_can_not_be_written_is_an_error() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for input in [":help", ":type 1", ":time 1"] {
            let error = shell().run(input, &mut Closed, &mut Vec::new());
            assert_eq!(error.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        }
    }

    #[test]
    #[should_panic(expected = "two commands are called :time")]
    fn a_name_is_taken_once() {
        shell().add(time());
    }

    #[test]
    #[should_panic(expected = "is not the name of a command")]
    fn a_name_is_one_word() {
        shell().add(Command {
            name: ":a b",
            ..time()
        });
    }

    #[test]
    fn enter_asks_the_repl_for_its_code() {
        assert_eq!(
            enter("a|b"),
            (Enter::Open(1), asked(r#"enter "ab" 1"#)),
            "code"
        );
        assert_eq!(
            enter(" :type  ab|c "),
            (Enter::Open(2), asked(r#"enter "abc " 2"#)),
            "the code of a command"
        );
        assert_eq!(
            enter(":ty|pe abc"),
            (Enter::Open(3), asked(r#"enter "abc" 3"#)),
            "a cursor before the code"
        );
    }

    #[test]
    fn enter_runs_a_command_with_no_code() {
        for marked in [
            ":quit|",
            ":type|",
            ":type |",
            ":typ x|",
            ":quit now|",
            ":theme {|",
        ] {
            assert_eq!(enter(marked), (Enter::Run, vec![]), "{marked:?}");
        }
    }

    #[test]
    fn a_cursor_goes_back_to_a_boundary() {
        let mut shell = shell();
        // `é` is two bytes.
        shell.enter("é", 1);
        shell.enter(":type é", 7);
        shell.enter("é", 9);
        shell.complete("aé", 2);
        assert_eq!(
            shell.repl.asked,
            [
                r#"enter "é" 0"#,
                r#"enter "é" 0"#,
                r#"enter "é" 2"#,
                r#"complete "aé" 1"#
            ]
        );
    }

    #[test]
    fn tab_completes_the_name_of_a_command() {
        assert_eq!(
            complete(":|").0,
            candidates(0, &[":help", ":quit", ":theme ", ":time ", ":type "])
        );
        assert_eq!(
            complete(" :t|h").0,
            candidates(1, &[":theme ", ":time ", ":type "])
        );
        assert_eq!(complete(":q|").0, candidates(0, &[":quit"]));
        assert_eq!(complete(":x|"), (Completion::Nothing, vec![]));
    }

    #[test]
    fn tab_asks_the_repl_for_its_code() {
        assert_eq!(complete("ab|").0, candidates(1, &["name"]));
        assert_eq!(
            complete(":type ab|"),
            (candidates(7, &["name"]), asked(r#"complete "ab" 2"#))
        );
        assert_eq!(complete("  |").0, Completion::Indent(4));
    }

    #[test]
    fn tab_does_nothing_in_the_word_of_a_command() {
        for marked in [":theme d|", ":quit |", "| :type x", ":type | x"] {
            assert_eq!(
                complete(marked),
                (Completion::Nothing, vec![]),
                "{marked:?}"
            );
        }
    }

    #[test]
    fn the_names_of_the_commands_say_what_they_take() {
        let names: Vec<_> = shell().commands().collect();
        assert_eq!(names[0], (":help", Arg::None));
        assert_eq!(names[4], (":theme", Arg::Word("[light|dark]")));
    }

    #[test]
    fn a_duration_is_said_in_its_own_unit() {
        assert_eq!(format_duration(Duration::from_secs(2)), "2.00 s");
        assert_eq!(format_duration(Duration::from_millis(5)), "5 ms");
        assert_eq!(format_duration(Duration::from_micros(7)), "7 µs");
        assert_eq!(format_duration(Duration::from_nanos(9)), "9 ns");
    }
}
