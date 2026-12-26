//! The syntax: an input is phrases separated by `;`.
//!
//! ```text
//! phrase = "type" Name ["<" Name] "(" [field ":" type, ..] ")"
//!        | ("let" | "var") name "=" expr
//!        | ("fn" | "def") name "(" [param ":" type, ..] ")" "->" type "=" expr
//!        | name "=" expr | "fail" | expr
//! type   = "Int" | Name | "fn" "(" [type, ..] ")" "->" type
//! expr   = "|" [param ":" type, ..] "|" expr | sum ["is" Name]
//! sum    = product (("+" | "-") product)*
//! product = postfix ("*" postfix)*
//! postfix = atom ("(" [expr, ..] ")" | "." field)*
//! atom   = number | name | Name "(" [expr, ..] ")" | "(" expr ")"
//! ```
//!
//! The name of a type starts with an uppercase letter, and any other with a
//! lowercase one.

use std::fmt;
use std::rc::Rc;

use crate::Refusal;

/// An input is a sequence of these.
#[derive(Clone, Debug, PartialEq)]
pub enum Phrase {
    /// A record type. Its values have the fields of the parent, and then its
    /// own.
    Type {
        /// Its name.
        name: String,
        /// The type it is a subtype of.
        parent: Option<String>,
        /// The fields it adds.
        fields: Vec<Param>,
    },
    /// A value that code already written keeps when the name is taken again.
    Let(String, Expr),
    /// A function that code already written keeps when the name is taken
    /// again.
    Fn(Function),
    /// A variable.
    Var(String, Expr),
    /// A new value for a variable, which code already written sees.
    Assign(String, Expr),
    /// A function that a later `def` of the name replaces, also in code
    /// already written.
    Def(Function),
    /// Shows the value.
    Show(Expr),
    /// Traps.
    Fail,
}

/// A function with a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// Its name.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// The type of its result.
    pub result: TypeName,
    /// Its result.
    pub body: Rc<Expr>,
}

/// A parameter, or a field.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: TypeName,
}

/// A type as it is written.
#[derive(Clone, Debug, PartialEq)]
pub enum TypeName {
    /// `Int`.
    Int,
    /// A record type.
    Record(String),
    /// The types of the parameters and of the result.
    Fn(Vec<TypeName>, Box<TypeName>),
}

/// An expression. It has no effect.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// A number.
    Int(i64),
    /// The value of a name.
    Name(String),
    /// Arithmetic that wraps around.
    Binary(Op, Box<Expr>, Box<Expr>),
    /// A call.
    Call(Box<Expr>, Vec<Expr>),
    /// A function with no name.
    Closure(Vec<Param>, Rc<Expr>),
    /// A record of this type.
    New(String, Vec<Expr>),
    /// A field of a record.
    Field(Box<Expr>, String),
    /// 1 if the record is of this type or of a subtype, else 0.
    Is(Box<Expr>, String),
}

/// An operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
}

/// The words that are not names.
pub const KEYWORDS: &[&str] = &["def", "fail", "fn", "is", "let", "type", "var"];

/// Writes `items` with commas between them.
fn list<T: fmt::Display>(f: &mut fmt::Formatter<'_>, items: &[T]) -> fmt::Result {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{item}")?;
    }
    Ok(())
}

impl fmt::Display for Phrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Phrase::Type {
                name,
                parent,
                fields,
            } => {
                write!(f, "type {name}")?;
                if let Some(parent) = parent {
                    write!(f, " < {parent}")?;
                }
                f.write_str("(")?;
                list(f, fields)?;
                f.write_str(")")
            }
            Phrase::Let(name, value) => write!(f, "let {name} = {value}"),
            Phrase::Fn(function) => write!(f, "fn {function}"),
            Phrase::Var(name, value) => write!(f, "var {name} = {value}"),
            Phrase::Assign(name, value) => write!(f, "{name} = {value}"),
            Phrase::Def(function) => write!(f, "def {function}"),
            Phrase::Show(value) => write!(f, "{value}"),
            Phrase::Fail => f.write_str("fail"),
        }
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}(", self.name)?;
        list(f, &self.params)?;
        write!(f, ") -> {} = {}", self.result, self.body)
    }
}

impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.ty)
    }
}

impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypeName::Int => f.write_str("Int"),
            TypeName::Record(name) => f.write_str(name),
            TypeName::Fn(params, result) => {
                f.write_str("fn(")?;
                list(f, params)?;
                write!(f, ") -> {result}")
            }
        }
    }
}

impl fmt::Display for Expr {
    /// Parentheses go around whatever could be read in another way.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Int(n) => write!(f, "{n}"),
            Expr::Name(name) => f.write_str(name),
            Expr::Binary(op, a, b) => {
                let op = match op {
                    Op::Add => '+',
                    Op::Sub => '-',
                    Op::Mul => '*',
                };
                write!(f, "({a} {op} {b})")
            }
            Expr::Call(callee, args) => {
                write!(f, "{callee}(")?;
                list(f, args)?;
                f.write_str(")")
            }
            Expr::Closure(params, body) => {
                f.write_str("(|")?;
                list(f, params)?;
                write!(f, "| {body})")
            }
            Expr::New(name, args) => {
                write!(f, "{name}(")?;
                list(f, args)?;
                f.write_str(")")
            }
            Expr::Field(record, name) => write!(f, "{record}.{name}"),
            Expr::Is(record, name) => write!(f, "({record} is {name})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Int(i64),
    /// A word that starts with a lowercase letter, also a keyword.
    Lower(String),
    Upper(String),
    /// A punctuation mark, or `->`.
    Mark(&'static str),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Int(n) => write!(f, "`{n}`"),
            Token::Lower(word) | Token::Upper(word) => write!(f, "`{word}`"),
            Token::Mark(mark) => write!(f, "`{mark}`"),
        }
    }
}

const MARKS: &[&str] = &[
    "->", "(", ")", "|", ",", ":", ";", ".", "=", "<", "+", "-", "*",
];

fn tokens(input: &str) -> Result<Vec<Token>, Refusal> {
    let mut tokens = Vec::new();
    let mut rest = input.trim_start();
    while let Some(first) = rest.chars().next() {
        let length;
        if first.is_ascii_alphanumeric() {
            length = rest
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            let word = &rest[..length];
            tokens.push(if first.is_ascii_digit() {
                Token::Int(
                    word.parse()
                        .map_err(|_| Refusal(format!("`{word}` is not a number")))?,
                )
            } else if first.is_ascii_uppercase() {
                Token::Upper(word.to_string())
            } else {
                Token::Lower(word.to_string())
            });
        } else {
            let mark = MARKS
                .iter()
                .find(|mark| rest.starts_with(**mark))
                .ok_or_else(|| Refusal(format!("unexpected `{first}`")))?;
            length = mark.len();
            tokens.push(Token::Mark(mark));
        }
        rest = rest[length..].trim_start();
    }
    Ok(tokens)
}

/// Reads an input.
pub fn parse(input: &str) -> Result<Vec<Phrase>, Refusal> {
    let mut parser = Parser::new(input)?;
    let mut phrases = Vec::new();
    while !parser.rest.is_empty() {
        phrases.push(parser.phrase()?);
        if !parser.rest.is_empty() {
            parser.expect(";")?;
        }
    }
    Ok(phrases)
}

/// Reads an expression alone.
pub fn parse_expr(input: &str) -> Result<Expr, Refusal> {
    let mut parser = Parser::new(input)?;
    let expr = parser.expr()?;
    match parser.rest.front() {
        None => Ok(expr),
        Some(token) => Err(Refusal(format!("unexpected {token}"))),
    }
}

/// How many parentheses `input` leaves open.
pub fn open_parentheses(input: &str) -> usize {
    input.chars().fold(0, |open: usize, c| match c {
        '(' => open + 1,
        ')' => open.saturating_sub(1),
        _ => open,
    })
}

struct Parser {
    /// What is still to be read, the next token first.
    rest: std::collections::VecDeque<Token>,
}

impl Parser {
    fn new(input: &str) -> Result<Parser, Refusal> {
        Ok(Parser {
            rest: tokens(input)?.into(),
        })
    }

    /// Returns `true` and goes past the mark if it is next, `false` otherwise.
    fn eat(&mut self, mark: &str) -> bool {
        let found = matches!(self.rest.front(), Some(Token::Mark(m)) if *m == mark);
        if found {
            self.rest.pop_front();
        }
        found
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = matches!(self.rest.front(), Some(Token::Lower(w)) if w == word);
        if found {
            self.rest.pop_front();
        }
        found
    }

    fn unexpected<T>(&self, token: Option<Token>, wanted: &str) -> Result<T, Refusal> {
        Err(Refusal(match token {
            Some(token) => format!("expected {wanted}, found {token}"),
            None => format!("expected {wanted}, found the end"),
        }))
    }

    fn expect(&mut self, mark: &str) -> Result<(), Refusal> {
        if self.eat(mark) {
            return Ok(());
        }
        let found = self.rest.pop_front();
        self.unexpected(found, &format!("`{mark}`"))
    }

    fn lower(&mut self) -> Result<String, Refusal> {
        match self.rest.pop_front() {
            Some(Token::Lower(name)) if !KEYWORDS.contains(&name.as_str()) => Ok(name),
            other => self.unexpected(other, "a name"),
        }
    }

    fn upper(&mut self) -> Result<String, Refusal> {
        match self.rest.pop_front() {
            Some(Token::Upper(name)) if name != "Int" => Ok(name),
            other => self.unexpected(other, "the name of a record type"),
        }
    }

    /// Items with commas between them, up to the mark `end`.
    fn list<T>(
        &mut self,
        end: &str,
        item: impl Fn(&mut Parser) -> Result<T, Refusal>,
    ) -> Result<Vec<T>, Refusal> {
        let mut items = Vec::new();
        if self.eat(end) {
            return Ok(items);
        }
        loop {
            items.push(item(self)?);
            if self.eat(end) {
                return Ok(items);
            }
            self.expect(",")?;
        }
    }

    fn phrase(&mut self) -> Result<Phrase, Refusal> {
        if self.eat_word("fail") {
            return Ok(Phrase::Fail);
        }
        if self.eat_word("type") {
            let name = self.upper()?;
            let parent = if self.eat("<") {
                Some(self.upper()?)
            } else {
                None
            };
            self.expect("(")?;
            let fields = self.list(")", Parser::param)?;
            return Ok(Phrase::Type {
                name,
                parent,
                fields,
            });
        }
        if self.eat_word("fn") {
            return Ok(Phrase::Fn(self.function()?));
        }
        if self.eat_word("def") {
            return Ok(Phrase::Def(self.function()?));
        }
        let definition: Option<fn(String, Expr) -> Phrase> = if self.eat_word("let") {
            Some(Phrase::Let)
        } else if self.eat_word("var") {
            Some(Phrase::Var)
        } else if self.rest.get(1) == Some(&Token::Mark("=")) {
            Some(Phrase::Assign)
        } else {
            None
        };
        let Some(definition) = definition else {
            return Ok(Phrase::Show(self.expr()?));
        };
        let name = self.lower()?;
        self.expect("=")?;
        Ok(definition(name, self.expr()?))
    }

    fn function(&mut self) -> Result<Function, Refusal> {
        let name = self.lower()?;
        self.expect("(")?;
        let params = self.list(")", Parser::param)?;
        self.expect("->")?;
        let result = self.type_name()?;
        self.expect("=")?;
        Ok(Function {
            name,
            params,
            result,
            body: Rc::new(self.expr()?),
        })
    }

    fn param(&mut self) -> Result<Param, Refusal> {
        let name = self.lower()?;
        self.expect(":")?;
        Ok(Param {
            name,
            ty: self.type_name()?,
        })
    }

    fn type_name(&mut self) -> Result<TypeName, Refusal> {
        if self.eat_word("fn") {
            self.expect("(")?;
            let params = self.list(")", Parser::type_name)?;
            self.expect("->")?;
            return Ok(TypeName::Fn(params, Box::new(self.type_name()?)));
        }
        match self.rest.pop_front() {
            Some(Token::Upper(name)) if name == "Int" => Ok(TypeName::Int),
            Some(Token::Upper(name)) => Ok(TypeName::Record(name)),
            other => self.unexpected(other, "a type"),
        }
    }

    fn expr(&mut self) -> Result<Expr, Refusal> {
        if self.eat("|") {
            let params = self.list("|", Parser::param)?;
            return Ok(Expr::Closure(params, Rc::new(self.expr()?)));
        }
        let mut left = self.product()?;
        loop {
            let op = if self.eat("+") {
                Op::Add
            } else if self.eat("-") {
                Op::Sub
            } else {
                break;
            };
            left = Expr::Binary(op, Box::new(left), Box::new(self.product()?));
        }
        if self.eat_word("is") {
            left = Expr::Is(Box::new(left), self.upper()?);
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Expr, Refusal> {
        let mut left = self.postfix()?;
        while self.eat("*") {
            left = Expr::Binary(Op::Mul, Box::new(left), Box::new(self.postfix()?));
        }
        Ok(left)
    }

    fn postfix(&mut self) -> Result<Expr, Refusal> {
        let mut expr = self.atom()?;
        loop {
            if self.eat("(") {
                expr = Expr::Call(Box::new(expr), self.list(")", Parser::expr)?);
            } else if self.eat(".") {
                expr = Expr::Field(Box::new(expr), self.lower()?);
            } else {
                return Ok(expr);
            }
        }
    }

    fn atom(&mut self) -> Result<Expr, Refusal> {
        if self.eat("(") {
            let expr = self.expr()?;
            self.expect(")")?;
            return Ok(expr);
        }
        match self.rest.pop_front() {
            Some(Token::Int(n)) => Ok(Expr::Int(n)),
            Some(Token::Upper(name)) if name != "Int" => {
                self.expect("(")?;
                Ok(Expr::New(name, self.list(")", Parser::expr)?))
            }
            Some(Token::Lower(name)) if !KEYWORDS.contains(&name.as_str()) => Ok(Expr::Name(name)),
            other => self.unexpected(other, "an expression"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(input: &str) -> String {
        let phrases = parse(input).unwrap();
        let shown: Vec<String> = phrases.iter().map(Phrase::to_string).collect();
        let shown = shown.join("; ");
        assert_eq!(parse(&shown), Ok(phrases), "{input}");
        shown
    }

    #[test]
    fn an_input_is_read_and_written() {
        for (input, expected) in [
            ("", ""),
            ("1+2*3-4", "((1 + (2 * 3)) - 4)"),
            ("a.b(1)(2).c is A", "(a.b(1)(2).c is A)"),
            (
                "type A(x: Int, f: fn(Int, A) -> A);type B<A()",
                "type A(x: Int, f: fn(Int, A) -> A); type B < A()",
            ),
            (
                "let x=|a: Int| |b: Int| a+b",
                "let x = (|a: Int| (|b: Int| (a + b)))",
            ),
            ("var x=A(1, 2);x=| | 1;", "var x = A(1, 2); x = (|| 1)"),
            (
                "fn f() -> Int = 1;def g(a: Int) -> Int = f()",
                "fn f() -> Int = 1; def g(a: Int) -> Int = f()",
            ),
            ("fail", "fail"),
        ] {
            assert_eq!(shown(input), expected);
        }
    }

    #[test]
    fn what_can_not_be_read_is_refused() {
        for (input, expected) in [
            ("1 +", "expected an expression, found the end"),
            ("1 2", "expected `;`, found `2`"),
            ("let fn = 1", "expected a name, found `fn`"),
            ("type a()", "expected the name of a record type, found `a`"),
            ("let x = Int", "expected an expression, found `Int`"),
            ("fn f() -> 1 = 1", "expected a type, found `1`"),
            ("f(1; 2)", "expected `,`, found `;`"),
            ("é", "unexpected `é`"),
            (
                "99999999999999999999",
                "`99999999999999999999` is not a number",
            ),
        ] {
            assert_eq!(parse(input), Err(Refusal(expected.to_string())), "{input}");
        }
        assert_eq!(
            parse_expr("1; 2"),
            Err(Refusal("unexpected `;`".to_string()))
        );
    }

    #[test]
    fn the_open_parentheses_are_counted() {
        assert_eq!(open_parentheses("f((1), (2"), 2);
        assert_eq!(open_parentheses(")f()"), 0);
    }
}
