//! Formulas of calculated fields (specification §5, P02-US04): an
//! expression over the ticket's own fields, such as
//! `if(isEmpty(due), empty, due - start)`, typed when it is saved.
//!
//! A formula runs nothing else: no script, no loop, no clock, no other
//! ticket. Its value therefore only changes when the ticket does, and two
//! computations of the same ticket always agree.
//!
//! Values are numbers, texts, dates and yes/no. Any may be empty: a
//! calculation on an empty value is empty, as is a division by zero; a
//! comparison is always yes or no (`=` holds between two empty values, `<`
//! never with one); `&` joins an empty value as an empty text.

use std::collections::{BTreeMap, BTreeSet};

use crate::dates::Date;
use crate::fields::{Kind, MAX_DECIMALS, Options, SHORT_TEXT_MAX_CHARS, Value};

/// Longest formula, in characters.
pub const MAX_CHARS: usize = 1_000;
/// Deepest nesting of parentheses, functions and signs.
pub const MAX_NESTING: usize = 40;
/// Beyond, a number has lost its decimals: the value is empty.
const MAX_NUMBER: f64 = 1e15;

/// The type of an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Number,
    Text,
    Date,
    Bool,
    /// A field whose value has no use here but to be empty or not (a list,
    /// a user…): only `isEmpty` takes it.
    Other,
    /// `empty`, which goes with any type.
    Empty,
}

impl Type {
    /// What a field of `kind` is in a formula.
    pub const fn of(kind: Kind) -> Self {
        match kind {
            Kind::Number => Self::Number,
            Kind::ShortText | Kind::Url => Self::Text,
            Kind::Date => Self::Date,
            Kind::Checkbox => Self::Bool,
            Kind::RichText
            | Kind::DateTime
            | Kind::SingleSelect
            | Kind::MultiSelect
            | Kind::CascadingSelect
            | Kind::User
            | Kind::Group
            | Kind::Labels
            | Kind::IssueLink => Self::Other,
        }
    }
}

/// Whether a field of `kind` may be calculated.
pub const fn can_calculate(kind: Kind) -> bool {
    matches!(kind, Kind::Number | Kind::ShortText | Kind::Date | Kind::Checkbox)
}

/// Why a formula is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Nothing is written.
    Required,
    TooLong,
    TooDeep,
    /// Not an expression: the character or word at fault is at the span.
    Syntax,
    UnknownField,
    UnknownFunction,
    /// Not the number of arguments the function takes.
    Arguments,
    /// A value of another type is expected.
    TypeMismatch,
    /// A field whose type no formula computes with.
    UnsupportedField,
    /// The result is not of the type of the field.
    ResultType,
    /// It depends on itself, directly or through other calculated fields.
    Cycle,
}

impl Reason {
    /// A stable code, for the API and the translations.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::TooLong => "too_long",
            Self::TooDeep => "too_deep",
            Self::Syntax => "formula_syntax",
            Self::UnknownField => "unknown_field",
            Self::UnknownFunction => "unknown_function",
            Self::Arguments => "formula_arguments",
            Self::TypeMismatch => "formula_type",
            Self::UnsupportedField => "formula_unsupported_field",
            Self::ResultType => "formula_result",
            Self::Cycle => "formula_cycle",
        }
    }
}

/// An error and where it is, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormulaError {
    pub reason: Reason,
    pub position: usize,
    pub length: usize,
}

/// What a formula reads of its ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Summary,
    Priority,
    Start,
    Due,
    /// A field of the configuration.
    Field(u128),
}

/// The fields every ticket has, by the name the query language gives them.
pub const SYSTEM_NAMES: [(&str, Source, Type); 4] = [
    ("summary", Source::Summary, Type::Text),
    ("priority", Source::Priority, Type::Text),
    ("start", Source::Start, Type::Date),
    ("due", Source::Due, Type::Date),
];

/// A function of the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    If,
    IsEmpty,
    IfEmpty,
    Min,
    Max,
    Round,
    Floor,
    Ceil,
    Abs,
    Date,
    Year,
    Month,
    Day,
    Weekday,
    Length,
    Upper,
    Lower,
    Left,
    Contains,
}

impl Function {
    pub const ALL: [Self; 19] = [
        Self::If,
        Self::IsEmpty,
        Self::IfEmpty,
        Self::Min,
        Self::Max,
        Self::Round,
        Self::Floor,
        Self::Ceil,
        Self::Abs,
        Self::Date,
        Self::Year,
        Self::Month,
        Self::Day,
        Self::Weekday,
        Self::Length,
        Self::Upper,
        Self::Lower,
        Self::Left,
        Self::Contains,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::If => "if",
            Self::IsEmpty => "isEmpty",
            Self::IfEmpty => "ifEmpty",
            Self::Min => "min",
            Self::Max => "max",
            Self::Round => "round",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Abs => "abs",
            Self::Date => "date",
            Self::Year => "year",
            Self::Month => "month",
            Self::Day => "day",
            Self::Weekday => "weekday",
            Self::Length => "length",
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::Left => "left",
            Self::Contains => "contains",
        }
    }

    /// The function named `name`, any case.
    fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|f| f.as_str().eq_ignore_ascii_case(name))
    }

    /// The fewest and most arguments it takes.
    const fn arity(self) -> (usize, usize) {
        match self {
            Self::If | Self::Date => (3, 3),
            Self::IfEmpty | Self::Left | Self::Contains => (2, 2),
            Self::Min | Self::Max => (1, 20),
            Self::Round => (1, 2),
            Self::IsEmpty
            | Self::Floor
            | Self::Ceil
            | Self::Abs
            | Self::Year
            | Self::Month
            | Self::Day
            | Self::Weekday
            | Self::Length
            | Self::Upper
            | Self::Lower => (1, 1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Join,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Literal(Computed),
    Read(Source),
    Not(Box<Expr>),
    Negate(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Call(Function, Vec<Expr>),
}

/// A value while a formula is computed.
#[derive(Debug, Clone, PartialEq)]
pub enum Computed {
    Empty,
    Number(f64),
    Text(String),
    Date(Date),
    Bool(bool),
}

// --- Words ------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Word(String),
    Symbol(&'static str),
    End,
}

#[derive(Debug, Clone)]
struct Lexeme {
    token: Token,
    at: usize,
    len: usize,
}

/// Longer ones first: `<=` is not `<`.
const SYMBOLS: [&str; 14] = [
    "!=", "<=", ">=", "=", "<", ">", "+", "-", "*", "/", "&", "(", ")", ",",
];

fn error(reason: Reason, position: usize, length: usize) -> FormulaError {
    FormulaError {
        reason,
        position,
        length,
    }
}

fn lex(text: &str) -> Result<Vec<Lexeme>, FormulaError> {
    let chars: Vec<char> = text.chars().collect();
    let mut lexemes = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let start = i;
        let token = if c.is_whitespace() {
            i += 1;
            continue;
        } else if c.is_ascii_digit() {
            while chars.get(i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                i += 1;
            }
            let digits: String = chars[start..i].iter().collect();
            let number = digits.parse().ok().filter(|_| !digits.ends_with('.'));
            Token::Number(number.ok_or_else(|| error(Reason::Syntax, start, i - start))?)
        } else if c == '"' || c == '\'' {
            let mut content = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err(error(Reason::Syntax, start, chars.len() - start)),
                    Some(&end) if end == c => break,
                    // `\"` and `\\`; anything else keeps its backslash.
                    Some('\\') if matches!(chars.get(i + 1), Some('\\' | '"' | '\'')) => {
                        content.extend(chars.get(i + 1));
                        i += 2;
                    }
                    Some(&other) => {
                        content.push(other);
                        i += 1;
                    }
                }
            }
            i += 1;
            Token::Text(content)
        } else if c.is_ascii_alphabetic() {
            while chars
                .get(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
            {
                i += 1;
            }
            Token::Word(chars[start..i].iter().collect())
        } else {
            let symbol = SYMBOLS
                .into_iter()
                .find(|s| s.chars().enumerate().all(|(n, c)| chars.get(i + n) == Some(&c)))
                .ok_or_else(|| error(Reason::Syntax, start, 1))?;
            i += symbol.len();
            Token::Symbol(symbol)
        };
        lexemes.push(Lexeme {
            token,
            at: start,
            len: i - start,
        });
    }
    lexemes.push(Lexeme {
        token: Token::End,
        at: chars.len(),
        len: 0,
    });
    Ok(lexemes)
}

// --- Expressions and their types --------------------------------------------

/// The fields a formula may name, by key.
pub type Names<'a> = BTreeMap<&'a str, (u128, Type)>;

/// An expression, its type and where it is written.
struct Typed {
    expr: Expr,
    ty: Type,
    at: usize,
    end: usize,
}

impl Typed {
    fn error(&self, reason: Reason) -> FormulaError {
        error(reason, self.at, self.end - self.at)
    }

    /// Fails unless it is of type `wanted`, or empty.
    fn expect(&self, wanted: Type) -> Result<(), FormulaError> {
        match self.ty {
            Type::Other => Err(self.error(Reason::UnsupportedField)),
            ty if ty == wanted || ty == Type::Empty => Ok(()),
            _ => Err(self.error(Reason::TypeMismatch)),
        }
    }
}

/// The type both have, one being possibly `empty`; the second is at fault.
fn same(a: &Typed, b: &Typed) -> Result<Type, FormulaError> {
    for side in [a, b] {
        if side.ty == Type::Other {
            return Err(side.error(Reason::UnsupportedField));
        }
    }
    if a.ty == Type::Empty {
        return Ok(b.ty);
    }
    b.expect(a.ty)?;
    Ok(a.ty)
}

struct Parser<'a> {
    lexemes: Vec<Lexeme>,
    next: usize,
    nesting: usize,
    names: &'a Names<'a>,
}

impl Parser<'_> {
    fn peek(&self) -> &Lexeme {
        // `End` is last and never taken.
        &self.lexemes[self.next.min(self.lexemes.len() - 1)]
    }

    fn unexpected(&self) -> FormulaError {
        let Lexeme { at, len, .. } = self.peek();
        error(Reason::Syntax, *at, *len)
    }

    /// Takes the symbol `symbol` if it comes next.
    fn take(&mut self, symbol: &str) -> bool {
        let found = matches!(&self.peek().token, Token::Symbol(s) if *s == symbol);
        self.next += usize::from(found);
        found
    }

    fn take_word(&mut self, word: &str) -> bool {
        let found = matches!(&self.peek().token, Token::Word(w) if w.eq_ignore_ascii_case(word));
        self.next += usize::from(found);
        found
    }

    fn require(&mut self, symbol: &str) -> Result<(), FormulaError> {
        if self.take(symbol) {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    /// Where the last word taken ends.
    fn end(&self) -> usize {
        self.next
            .checked_sub(1)
            .and_then(|i| self.lexemes.get(i))
            .map_or(0, |l| l.at + l.len)
    }

    /// Runs `inner` one level deeper.
    fn nested(
        &mut self,
        inner: impl FnOnce(&mut Self) -> Result<Typed, FormulaError>,
    ) -> Result<Typed, FormulaError> {
        if self.nesting == MAX_NESTING {
            let Lexeme { at, len, .. } = self.peek();
            return Err(error(Reason::TooDeep, *at, *len));
        }
        self.nesting += 1;
        let result = inner(self);
        self.nesting -= 1;
        result
    }

    fn binary(op: Op, ty: Type, a: Typed, b: Typed) -> Typed {
        Typed {
            at: a.at,
            end: b.end,
            ty,
            expr: Expr::Binary(op, Box::new(a.expr), Box::new(b.expr)),
        }
    }

    fn or(&mut self) -> Result<Typed, FormulaError> {
        let mut left = self.and()?;
        while self.take_word("or") {
            let right = self.and()?;
            left.expect(Type::Bool)?;
            right.expect(Type::Bool)?;
            left = Self::binary(Op::Or, Type::Bool, left, right);
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Typed, FormulaError> {
        let mut left = self.not()?;
        while self.take_word("and") {
            let right = self.not()?;
            left.expect(Type::Bool)?;
            right.expect(Type::Bool)?;
            left = Self::binary(Op::And, Type::Bool, left, right);
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Typed, FormulaError> {
        let at = self.peek().at;
        if !self.take_word("not") {
            return self.comparison();
        }
        let inner = self.nested(Self::not)?;
        inner.expect(Type::Bool)?;
        Ok(Typed {
            at,
            end: inner.end,
            ty: Type::Bool,
            expr: Expr::Not(Box::new(inner.expr)),
        })
    }

    fn comparison(&mut self) -> Result<Typed, FormulaError> {
        let left = self.join()?;
        let op = match self.peek().token {
            Token::Symbol("=") => Op::Eq,
            Token::Symbol("!=") => Op::Ne,
            Token::Symbol("<") => Op::Lt,
            Token::Symbol("<=") => Op::Le,
            Token::Symbol(">") => Op::Gt,
            Token::Symbol(">=") => Op::Ge,
            _ => return Ok(left),
        };
        self.next += 1;
        let right = self.join()?;
        let ty = same(&left, &right)?;
        // Yes is not more than no.
        if ty == Type::Bool && !matches!(op, Op::Eq | Op::Ne) {
            return Err(left.error(Reason::TypeMismatch));
        }
        Ok(Self::binary(op, Type::Bool, left, right))
    }

    fn join(&mut self) -> Result<Typed, FormulaError> {
        let mut left = self.sum()?;
        while self.take("&") {
            let right = self.sum()?;
            for side in [&left, &right] {
                match side.ty {
                    Type::Other => return Err(side.error(Reason::UnsupportedField)),
                    Type::Bool => return Err(side.error(Reason::TypeMismatch)),
                    Type::Number | Type::Text | Type::Date | Type::Empty => {}
                }
            }
            left = Self::binary(Op::Join, Type::Text, left, right);
        }
        Ok(left)
    }

    fn sum(&mut self) -> Result<Typed, FormulaError> {
        let mut left = self.product()?;
        loop {
            let op = if self.take("+") {
                Op::Add
            } else if self.take("-") {
                Op::Sub
            } else {
                return Ok(left);
            };
            let right = self.product()?;
            let ty = match (left.ty, right.ty, op) {
                // The days between two dates.
                (Type::Date, Type::Date, Op::Sub) => Type::Number,
                (Type::Date, _, _) => {
                    right.expect(Type::Number)?;
                    Type::Date
                }
                (Type::Number, Type::Date, Op::Add) => Type::Date,
                _ => {
                    left.expect(Type::Number)?;
                    right.expect(Type::Number)?;
                    Type::Number
                }
            };
            left = Self::binary(op, ty, left, right);
        }
    }

    fn product(&mut self) -> Result<Typed, FormulaError> {
        let mut left = self.sign()?;
        loop {
            let op = if self.take("*") {
                Op::Mul
            } else if self.take("/") {
                Op::Div
            } else {
                return Ok(left);
            };
            let right = self.sign()?;
            left.expect(Type::Number)?;
            right.expect(Type::Number)?;
            left = Self::binary(op, Type::Number, left, right);
        }
    }

    fn sign(&mut self) -> Result<Typed, FormulaError> {
        let at = self.peek().at;
        if !self.take("-") {
            return self.primary();
        }
        let inner = self.nested(Self::sign)?;
        inner.expect(Type::Number)?;
        Ok(Typed {
            at,
            end: inner.end,
            ty: Type::Number,
            expr: Expr::Negate(Box::new(inner.expr)),
        })
    }

    fn primary(&mut self) -> Result<Typed, FormulaError> {
        let Lexeme { token, at, len } = self.peek().clone();
        let literal = |value, ty| Typed {
            expr: Expr::Literal(value),
            ty,
            at,
            end: at + len,
        };
        let typed = match token {
            Token::Number(number) => literal(Computed::Number(number), Type::Number),
            Token::Text(content) => literal(text(&content), Type::Text),
            Token::Symbol("(") => {
                self.next += 1;
                let inner = self.nested(Self::or)?;
                self.require(")")?;
                return Ok(Typed {
                    at,
                    end: self.end(),
                    ..inner
                });
            }
            Token::Word(word) => {
                self.next += 1;
                if self.take("(") {
                    return self.call(&word, at, len);
                }
                return self.name(&word, at, len);
            }
            Token::Symbol(_) | Token::End => return Err(self.unexpected()),
        };
        self.next += 1;
        Ok(typed)
    }

    /// A word on its own: a constant or a field.
    fn name(&self, word: &str, at: usize, len: usize) -> Result<Typed, FormulaError> {
        let lower = word.to_ascii_lowercase();
        let (expr, ty) = match lower.as_str() {
            "true" => (Expr::Literal(Computed::Bool(true)), Type::Bool),
            "false" => (Expr::Literal(Computed::Bool(false)), Type::Bool),
            "empty" => (Expr::Literal(Computed::Empty), Type::Empty),
            "and" | "or" | "not" => return Err(error(Reason::Syntax, at, len)),
            name => {
                let system = SYSTEM_NAMES.into_iter().find(|(n, ..)| *n == name);
                let (source, ty) = system
                    .map(|(_, source, ty)| (source, ty))
                    .or_else(|| self.names.get(name).map(|(id, ty)| (Source::Field(*id), *ty)))
                    .ok_or_else(|| error(Reason::UnknownField, at, len))?;
                (Expr::Read(source), ty)
            }
        };
        Ok(Typed {
            expr,
            ty,
            at,
            end: at + len,
        })
    }

    /// The arguments of `word`, whose parenthesis was just opened.
    fn call(&mut self, word: &str, at: usize, len: usize) -> Result<Typed, FormulaError> {
        let function = Function::parse(word).ok_or_else(|| error(Reason::UnknownFunction, at, len))?;
        let mut args = Vec::new();
        if !self.take(")") {
            loop {
                args.push(self.nested(Self::or)?);
                if !self.take(",") {
                    break;
                }
            }
            self.require(")")?;
        }
        let end = self.end();
        let (fewest, most) = function.arity();
        if !(fewest..=most).contains(&args.len()) {
            return Err(error(Reason::Arguments, at, end - at));
        }
        let ty = result_type(function, &args)?;
        Ok(Typed {
            expr: Expr::Call(function, args.into_iter().map(|a| a.expr).collect()),
            ty,
            at,
            end,
        })
    }
}

/// The type `function` gives with `args`, whose number is right.
fn result_type(function: Function, args: &[Typed]) -> Result<Type, FormulaError> {
    let all = |wanted: Type, ty: Type| args.iter().try_for_each(|a| a.expect(wanted)).map(|()| ty);
    match function {
        Function::If => {
            args[0].expect(Type::Bool)?;
            same(&args[1], &args[2])
        }
        Function::IsEmpty => Ok(Type::Bool),
        Function::IfEmpty => same(&args[0], &args[1]),
        Function::Min | Function::Max => {
            let first = args.iter().find(|a| a.ty != Type::Empty).unwrap_or(&args[0]);
            if !matches!(first.ty, Type::Number | Type::Date | Type::Empty) {
                first.expect(Type::Number)?;
            }
            all(first.ty, first.ty)
        }
        Function::Round | Function::Floor | Function::Ceil | Function::Abs => all(Type::Number, Type::Number),
        Function::Date => all(Type::Number, Type::Date),
        Function::Year | Function::Month | Function::Day | Function::Weekday => all(Type::Date, Type::Number),
        Function::Length => all(Type::Text, Type::Number),
        Function::Upper | Function::Lower => all(Type::Text, Type::Text),
        Function::Left => {
            args[0].expect(Type::Text)?;
            args[1].expect(Type::Number)?;
            Ok(Type::Text)
        }
        Function::Contains => all(Type::Text, Type::Bool),
    }
}

/// A formula read and typed.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    expr: Expr,
    /// What it reads of the ticket.
    pub sources: BTreeSet<Source>,
}

impl Formula {
    /// Reads `text`, whose result goes in a field of `kind`.
    pub fn read(text: &str, kind: Kind, names: &Names<'_>) -> Result<Self, FormulaError> {
        let length = text.chars().count();
        if text.trim().is_empty() {
            return Err(error(Reason::Required, 0, 0));
        }
        if length > MAX_CHARS {
            return Err(error(Reason::TooLong, MAX_CHARS, length - MAX_CHARS));
        }
        let mut parser = Parser {
            lexemes: lex(text)?,
            next: 0,
            nesting: 0,
            names,
        };
        let typed = parser.or()?;
        if parser.peek().token != Token::End {
            return Err(parser.unexpected());
        }
        let wanted = Type::of(kind);
        if typed.ty == Type::Other {
            return Err(typed.error(Reason::UnsupportedField));
        }
        if typed.ty != wanted || !can_calculate(kind) {
            return Err(typed.error(Reason::ResultType));
        }
        let mut sources = BTreeSet::new();
        collect(&typed.expr, &mut sources);
        Ok(Self {
            expr: typed.expr,
            sources,
        })
    }

    /// Its value on `ticket`, as a field of `kind` with `options` holds it.
    pub fn value(&self, ticket: &Ticket<'_>, kind: Kind, options: &Options) -> Value {
        held(eval(&self.expr, ticket), kind, options)
    }
}

fn collect(expr: &Expr, sources: &mut BTreeSet<Source>) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Read(source) => {
            sources.insert(*source);
        }
        Expr::Not(inner) | Expr::Negate(inner) => collect(inner, sources),
        Expr::Binary(_, a, b) => {
            collect(a, sources);
            collect(b, sources);
        }
        Expr::Call(_, args) => args.iter().for_each(|a| collect(a, sources)),
    }
}

// --- Values -----------------------------------------------------------------

/// What formulas read of a ticket.
#[derive(Debug, Clone, Copy)]
pub struct Ticket<'a> {
    pub summary: &'a str,
    pub priority: &'a str,
    pub start: Option<Date>,
    pub due: Option<Date>,
    pub fields: &'a BTreeMap<u128, Value>,
}

impl Ticket<'_> {
    fn read(&self, source: Source) -> Computed {
        match source {
            Source::Summary => text(self.summary),
            Source::Priority => text(self.priority),
            Source::Start => self.start.map_or(Computed::Empty, Computed::Date),
            Source::Due => self.due.map_or(Computed::Empty, Computed::Date),
            Source::Field(id) => match self.fields.get(&id) {
                None | Some(Value::Null) => Computed::Empty,
                Some(Value::Number(number)) => Computed::Number(*number),
                Some(Value::Bool(yes)) => Computed::Bool(*yes),
                // A date, unless the field is a text that looks like one:
                // the types were checked, and `as_text` gives it back.
                Some(Value::Text(value)) => {
                    Date::parse(value).map_or_else(|| text(value.trim()), Computed::Date)
                }
                // Only `isEmpty` reads a list.
                Some(Value::List(items)) if items.is_empty() => Computed::Empty,
                Some(Value::List(_)) => Computed::Bool(true),
            },
        }
    }
}

/// A text; without a character, it is empty.
fn text(value: &str) -> Computed {
    if value.is_empty() {
        Computed::Empty
    } else {
        Computed::Text(value.to_owned())
    }
}

fn number(value: f64) -> Computed {
    if value.is_finite() && value.abs() <= MAX_NUMBER {
        // No `-0`.
        Computed::Number(value + 0.0)
    } else {
        Computed::Empty
    }
}

impl Computed {
    const fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    const fn as_date(&self) -> Option<Date> {
        match self {
            Self::Date(date) => Some(*date),
            _ => None,
        }
    }

    /// An empty value is a no.
    const fn is_true(&self) -> bool {
        matches!(self, Self::Bool(true))
    }

    /// As `&` joins it.
    fn as_text(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
            Self::Date(date) => iso(*date),
            Self::Bool(yes) => yes.to_string(),
        }
    }
}

fn iso(date: Date) -> String {
    let (year, month, day) = date.ymd();
    format!("{year:04}-{month:02}-{day:02}")
}

/// `value` as a whole number, within what days and lengths use.
fn whole(value: f64) -> Option<i32> {
    let rounded = value.round();
    // Checked to fit.
    #[allow(clippy::cast_possible_truncation)]
    (rounded.abs() <= 10_000_000.0).then_some(rounded as i32)
}

/// Half away from zero: 2.5 is 3, and 1.005 is 1.01 despite its binary form.
fn rounded(value: f64, decimals: u8) -> f64 {
    let scale = 10f64.powi(i32::from(decimals.min(MAX_DECIMALS)));
    let scaled = value * scale;
    (scaled + scaled.signum() * scaled.abs().max(1.0) * 1e-12).round() / scale
}

/// A date far from any calendar (year 12000) is empty.
fn shifted(date: Date, days: f64) -> Computed {
    whole(days)
        .map(|days| date.add_days(days))
        .filter(|date| (1..=9999).contains(&date.ymd().0))
        .map_or(Computed::Empty, Computed::Date)
}

fn eval(expr: &Expr, ticket: &Ticket<'_>) -> Computed {
    match expr {
        Expr::Literal(value) => value.clone(),
        Expr::Read(source) => ticket.read(*source),
        Expr::Not(inner) => Computed::Bool(!eval(inner, ticket).is_true()),
        Expr::Negate(inner) => eval(inner, ticket)
            .as_number()
            .map_or(Computed::Empty, |n| number(-n)),
        Expr::Binary(Op::And, a, b) => Computed::Bool(eval(a, ticket).is_true() && eval(b, ticket).is_true()),
        Expr::Binary(Op::Or, a, b) => Computed::Bool(eval(a, ticket).is_true() || eval(b, ticket).is_true()),
        Expr::Binary(op, a, b) => binary(*op, &eval(a, ticket), &eval(b, ticket)),
        Expr::Call(Function::If, args) => {
            let chosen = if eval(&args[0], ticket).is_true() { 1 } else { 2 };
            eval(&args[chosen], ticket)
        }
        Expr::Call(function, args) => {
            let values: Vec<Computed> = args.iter().map(|a| eval(a, ticket)).collect();
            call(*function, &values)
        }
    }
}

fn binary(op: Op, a: &Computed, b: &Computed) -> Computed {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let order = match (a, b) {
        (Computed::Number(a), Computed::Number(b)) => a.partial_cmp(b),
        (Computed::Date(a), Computed::Date(b)) => Some(a.cmp(b)),
        (Computed::Bool(a), Computed::Bool(b)) => Some(a.cmp(b)),
        (Computed::Empty, Computed::Empty) => Some(Equal),
        (Computed::Empty, _) | (_, Computed::Empty) => None,
        // Texts, one of which may read as a date.
        _ => Some(a.as_text().cmp(&b.as_text())),
    };
    let any_empty = matches!(a, Computed::Empty) || matches!(b, Computed::Empty);
    match op {
        Op::Join => text(&(a.as_text() + &b.as_text())),
        Op::Eq => Computed::Bool(order == Some(Equal)),
        Op::Ne => Computed::Bool(order != Some(Equal)),
        Op::Lt => Computed::Bool(!any_empty && order == Some(Less)),
        Op::Le => Computed::Bool(!any_empty && matches!(order, Some(Less | Equal))),
        Op::Gt => Computed::Bool(!any_empty && order == Some(Greater)),
        Op::Ge => Computed::Bool(!any_empty && matches!(order, Some(Greater | Equal))),
        Op::And | Op::Or => Computed::Empty,
        Op::Add | Op::Sub | Op::Mul | Op::Div => calculated(op, a, b),
    }
}

fn calculated(op: Op, a: &Computed, b: &Computed) -> Computed {
    match (op, a, b) {
        (Op::Sub, Computed::Date(a), Computed::Date(b)) => number(f64::from(a.days_since(*b))),
        (Op::Add, Computed::Date(date), Computed::Number(days))
        | (Op::Add, Computed::Number(days), Computed::Date(date)) => shifted(*date, *days),
        (Op::Sub, Computed::Date(date), Computed::Number(days)) => shifted(*date, -days),
        (_, Computed::Number(a), Computed::Number(b)) => match op {
            Op::Add => number(a + b),
            Op::Sub => number(a - b),
            Op::Mul => number(a * b),
            // By zero: not finite, so empty.
            _ => number(a / b),
        },
        _ => Computed::Empty,
    }
}

fn call(function: Function, args: &[Computed]) -> Computed {
    let first = &args[0];
    let on_number = |f: &dyn Fn(f64) -> f64| first.as_number().map_or(Computed::Empty, |n| number(f(n)));
    let on_date = |f: &dyn Fn(Date) -> f64| first.as_date().map_or(Computed::Empty, |d| number(f(d)));
    let on_text = |f: &dyn Fn(&str) -> Computed| match first {
        Computed::Empty => Computed::Empty,
        value => f(&value.as_text()),
    };
    match function {
        // Evaluated apart, one branch only.
        Function::If => Computed::Empty,
        Function::IsEmpty => Computed::Bool(*first == Computed::Empty),
        Function::IfEmpty => args
            .iter()
            .find(|a| **a != Computed::Empty)
            .cloned()
            .unwrap_or(Computed::Empty),
        // Among those that are not empty.
        Function::Min | Function::Max => {
            let wanted = if function == Function::Min { Op::Lt } else { Op::Gt };
            args.iter()
                .filter(|a| **a != Computed::Empty)
                .fold(Computed::Empty, |best, value| {
                    if best == Computed::Empty || binary(wanted, value, &best).is_true() {
                        value.clone()
                    } else {
                        best
                    }
                })
        }
        Function::Round => {
            let decimals = match args.get(1) {
                None => Some(0),
                Some(value) => value
                    .as_number()
                    .and_then(whole)
                    .map(|d| u8::try_from(d.clamp(0, i32::from(MAX_DECIMALS))).unwrap_or(0)),
            };
            decimals.map_or(Computed::Empty, |d| on_number(&|n| rounded(n, d)))
        }
        Function::Floor => on_number(&f64::floor),
        Function::Ceil => on_number(&f64::ceil),
        Function::Abs => on_number(&f64::abs),
        Function::Date => {
            let parts: Vec<i32> = args.iter().filter_map(|a| whole(a.as_number()?)).collect();
            let [year, month, day] = parts.as_slice() else {
                return Computed::Empty;
            };
            match (u32::try_from(*month), u32::try_from(*day)) {
                (Ok(month), Ok(day)) if (1..=9999).contains(year) => {
                    Date::from_ymd(*year, month, day).map_or(Computed::Empty, Computed::Date)
                }
                _ => Computed::Empty,
            }
        }
        Function::Year => on_date(&|d| f64::from(d.ymd().0)),
        Function::Month => on_date(&|d| f64::from(d.ymd().1)),
        Function::Day => on_date(&|d| f64::from(d.ymd().2)),
        // From 1, Monday, to 7.
        Function::Weekday => {
            on_date(&|d| f64::from(u32::try_from(d.weekday().index() + 1).unwrap_or_default()))
        }
        Function::Length => match first {
            Computed::Empty => Computed::Number(0.0),
            value => number(f64::from(
                u32::try_from(value.as_text().chars().count()).unwrap_or(u32::MAX),
            )),
        },
        Function::Upper => on_text(&|t| text(&t.to_uppercase())),
        Function::Lower => on_text(&|t| text(&t.to_lowercase())),
        Function::Left => match args[1].as_number().and_then(whole) {
            None => Computed::Empty,
            Some(count) => on_text(&|t| {
                text(
                    &t.chars()
                        .take(usize::try_from(count).unwrap_or(0))
                        .collect::<String>(),
                )
            }),
        },
        // Any case, as the search.
        Function::Contains => Computed::Bool(
            *first != Computed::Empty
                && args[1] != Computed::Empty
                && first
                    .as_text()
                    .to_lowercase()
                    .contains(&args[1].as_text().to_lowercase()),
        ),
    }
}

/// `value` as a field of `kind` holds it: rounded, shortened, or nothing.
fn held(value: Computed, kind: Kind, options: &Options) -> Value {
    match (kind, value) {
        (Kind::Number, Computed::Number(n)) => Value::Number(rounded(n, options.decimals.unwrap_or(0)) + 0.0),
        (Kind::Date, Computed::Date(date)) => Value::Text(iso(date)),
        (Kind::Checkbox, Computed::Bool(yes)) => Value::Bool(yes),
        (Kind::ShortText, value @ (Computed::Text(_) | Computed::Date(_))) => {
            let max = options.max_length.unwrap_or(SHORT_TEXT_MAX_CHARS) as usize;
            let line = value.as_text().replace(['\n', '\r'], " ");
            let line: String = line.trim().chars().take(max).collect();
            if line.is_empty() {
                Value::Null
            } else {
                Value::Text(line)
            }
        }
        _ => Value::Null,
    }
}

// --- The calculated fields of a configuration -------------------------------

/// A field of the configuration, calculated if it has a formula.
#[derive(Debug, Clone, Copy)]
pub struct FieldRef<'a> {
    pub id: u128,
    pub key: &'a str,
    pub kind: Kind,
    pub options: &'a Options,
    pub formula: Option<&'a str>,
}

/// The names formulas may use: the keys of `fields`.
pub fn names<'a>(fields: &[FieldRef<'a>]) -> Names<'a> {
    fields.iter().map(|f| (f.key, (f.id, Type::of(f.kind)))).collect()
}

#[derive(Debug, Clone)]
struct Step {
    id: u128,
    kind: Kind,
    options: Options,
    formula: Formula,
}

/// The formulas of a configuration, each after those it reads.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    steps: Vec<Step>,
}

impl Plan {
    /// The plan of `fields` and, by field, what is wrong in the formulas
    /// left out of it: unreadable, or depending on themselves. One that
    /// reads a field left out finds it empty.
    pub fn of(fields: &[FieldRef<'_>]) -> (Self, BTreeMap<u128, FormulaError>) {
        let names = names(fields);
        let mut errors = BTreeMap::new();
        let mut waiting = Vec::new();
        for field in fields {
            let Some(text) = field.formula else { continue };
            match Formula::read(text, field.kind, &names) {
                Ok(formula) => waiting.push(Step {
                    id: field.id,
                    kind: field.kind,
                    options: field.options.clone(),
                    formula,
                }),
                Err(e) => {
                    errors.insert(field.id, e);
                }
            }
        }
        let cyclic = in_cycle(&waiting);
        for field in fields.iter().filter(|f| cyclic.contains(&f.id)) {
            let length = field.formula.map_or(0, |text| text.chars().count());
            errors.insert(field.id, error(Reason::Cycle, 0, length));
        }
        waiting.retain(|step| !cyclic.contains(&step.id));
        // Without cycles, each round frees at least one.
        let mut steps: Vec<Step> = Vec::with_capacity(waiting.len());
        while !waiting.is_empty() {
            let blocked: BTreeSet<u128> = waiting.iter().map(|s| s.id).collect();
            let (ready, rest): (Vec<Step>, Vec<Step>) = waiting
                .into_iter()
                .partition(|step| reads(step).all(|id| !blocked.contains(&id)));
            if ready.is_empty() {
                break;
            }
            steps.extend(ready);
            waiting = rest;
        }
        (Self { steps }, errors)
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The value of each calculated field of `ticket` that `applies` to its
    /// type, `Null` when empty; one that does not apply reads as empty.
    pub fn compute(&self, ticket: &Ticket<'_>, applies: impl Fn(u128) -> bool) -> BTreeMap<u128, Value> {
        let mut fields = ticket.fields.clone();
        // What was stored is no input.
        for step in &self.steps {
            fields.remove(&step.id);
        }
        let mut computed = BTreeMap::new();
        for step in self.steps.iter().filter(|s| applies(s.id)) {
            let now = Ticket {
                fields: &fields,
                ..*ticket
            };
            let value = step.formula.value(&now, step.kind, &step.options);
            fields.insert(step.id, value.clone());
            computed.insert(step.id, value);
        }
        computed
    }
}

/// The fields of the configuration a step reads.
fn reads(step: &Step) -> impl Iterator<Item = u128> + '_ {
    step.formula.sources.iter().filter_map(|source| match source {
        Source::Field(id) => Some(*id),
        _ => None,
    })
}

/// The steps that lead back to themselves; one that only reads a cycle is
/// not in it.
fn in_cycle(steps: &[Step]) -> BTreeSet<u128> {
    let by_id: BTreeMap<u128, &Step> = steps.iter().map(|s| (s.id, s)).collect();
    steps
        .iter()
        .filter(|start| {
            let mut seen = BTreeSet::new();
            let mut next: Vec<u128> = reads(start).collect();
            while let Some(id) = next.pop() {
                if id == start.id {
                    return true;
                }
                if seen.insert(id)
                    && let Some(step) = by_id.get(&id)
                {
                    next.extend(reads(step));
                }
            }
            false
        })
        .map(|s| s.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const POINTS: u128 = 1;
    const HOURS: u128 = 2;
    const NOTE: u128 = 3;
    const DAY: u128 = 4;
    const OK: u128 = 5;
    const OWNER: u128 = 6;
    const TAGS: u128 = 7;

    static NONE: Options = Options {
        max_length: None,
        decimals: None,
        min: None,
        max: None,
        unit: None,
        multiple: None,
        values: None,
        source_id: None,
        formula: None,
    };

    fn field(id: u128, key: &str, kind: Kind) -> FieldRef<'_> {
        FieldRef {
            id,
            key,
            kind,
            options: &NONE,
            formula: None,
        }
    }

    fn fields() -> Vec<FieldRef<'static>> {
        vec![
            field(POINTS, "points", Kind::Number),
            field(HOURS, "hours", Kind::Number),
            field(NOTE, "note", Kind::ShortText),
            field(DAY, "day_of", Kind::Date),
            field(OK, "ok", Kind::Checkbox),
            field(OWNER, "owner", Kind::User),
            field(TAGS, "tags", Kind::Labels),
        ]
    }

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    fn values() -> BTreeMap<u128, Value> {
        BTreeMap::from([
            (POINTS, Value::Number(5.0)),
            (NOTE, Value::Text("Été".to_owned())),
            (DAY, Value::Text("2027-02-28".to_owned())),
            (OK, Value::Bool(true)),
            (TAGS, Value::List(vec![Value::Text("a".to_owned())])),
        ])
    }

    /// `text` on a ticket with two dates, no hours nor owner.
    fn compute(text: &str, kind: Kind) -> Value {
        let fields = values();
        let ticket = Ticket {
            summary: "Login fails",
            priority: "high",
            start: Some(date("2027-01-04")),
            due: Some(date("2027-01-15")),
            fields: &fields,
        };
        let options = Options {
            decimals: Some(2),
            ..Options::default()
        };
        let refs = self::fields();
        let formula = Formula::read(text, kind, &names(&refs)).unwrap_or_else(|e| panic!("{text}: {e:?}"));
        formula.value(&ticket, kind, &options)
    }

    fn num(text: &str) -> Option<f64> {
        match compute(text, Kind::Number) {
            Value::Number(n) => Some(n),
            Value::Null => None,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn yes(text: &str) -> bool {
        compute(text, Kind::Checkbox) == Value::Bool(true)
    }

    fn string(text: &str, kind: Kind) -> Option<String> {
        match compute(text, kind) {
            Value::Text(t) => Some(t),
            Value::Null => None,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn refused(text: &str, kind: Kind) -> (Reason, usize, usize) {
        let refs = fields();
        let e = Formula::read(text, kind, &names(&refs)).expect_err(text);
        (e.reason, e.position, e.length)
    }

    #[test]
    fn arithmetic_follows_the_usual_priorities() {
        assert_eq!(num("1 + 2 * 3"), Some(7.0));
        assert_eq!(num("(1 + 2) * 3"), Some(9.0));
        assert_eq!(num("10 - 4 - 3"), Some(3.0));
        assert_eq!(num("-points * -2"), Some(10.0));
        assert_eq!(num("2 - -1"), Some(3.0));
        assert_eq!(num("1 / 3"), Some(0.33));
        assert_eq!(num("Points / 2"), Some(2.5), "names in any case");
        assert_eq!(num("0.1 + 0.2"), Some(0.3));
    }

    #[test]
    fn an_empty_value_or_a_division_by_zero_is_empty() {
        assert_eq!(num("points + hours"), None);
        assert_eq!(num("points / 0"), None);
        assert_eq!(num("0 / 0"), None);
        assert_eq!(num("-hours"), None);
        assert_eq!(num("points + ifEmpty(hours, 0)"), Some(5.0));
        assert_eq!(num("1000000000000000 * 10"), None, "too large to be exact");
        assert_eq!(num("if(ok, empty, 1)"), None);
        assert_eq!(string("due + hours", Kind::Date), None);
    }

    #[test]
    fn comparisons_are_always_yes_or_no() {
        assert!(yes("points >= 5") && yes("points <= 5") && !yes("points > 5") && !yes("points < 5"));
        assert!(yes("note = 'Été'") && yes("note != 'été'"));
        assert!(yes("start < due") && yes("day_of > due"));
        assert!(yes("hours = empty") && !yes("hours != empty"));
        assert!(!yes("hours < 1") && !yes("hours >= 1") && yes("hours != 1"));
        assert!(
            !yes("hours <= empty"),
            "nothing is before or after an empty value"
        );
        assert!(yes("ok = true") && yes("priority = \"high\""));
    }

    #[test]
    fn conditions_combine() {
        assert!(yes("ok and points > 1") && !yes("ok and points > 9"));
        assert!(yes("false or ok") && yes("not false") && yes("NOT (ok AND false)"));
        assert!(yes("true or false and false"), "and before or");
        assert_eq!(num("if(points > 3, 1, 2)"), Some(1.0));
        assert_eq!(num("if(hours > 3, 1, 2)"), Some(2.0));
    }

    #[test]
    fn dates_are_counted_in_days() {
        assert_eq!(num("due - start"), Some(11.0));
        assert_eq!(string("due + 1", Kind::Date).as_deref(), Some("2027-01-16"));
        assert_eq!(string("2 + day_of", Kind::Date).as_deref(), Some("2027-03-02"));
        assert_eq!(string("start - 4", Kind::Date).as_deref(), Some("2026-12-31"));
        assert_eq!(string("start + 9000000", Kind::Date), None, "no such year");
        assert_eq!(
            string("date(2028, 2, 29)", Kind::Date).as_deref(),
            Some("2028-02-29")
        );
        assert_eq!(string("date(2027, 2, 29)", Kind::Date), None);
        assert_eq!(
            num("year(due) * 10000 + month(due) * 100 + day(due)"),
            Some(20_270_115.0)
        );
        assert_eq!(num("weekday(start)"), Some(1.0), "a Monday");
        assert_eq!(
            string("max(start, due, empty)", Kind::Date).as_deref(),
            Some("2027-01-15")
        );
    }

    #[test]
    fn texts_are_joined_and_cut() {
        let text = |formula| string(formula, Kind::ShortText);
        assert_eq!(text("note & ' ' & points").as_deref(), Some("Été 5"));
        assert_eq!(text("'due ' & due & hours").as_deref(), Some("due 2027-01-15"));
        assert_eq!(text("1.5 & ''").as_deref(), Some("1.5"));
        assert_eq!(text("upper(note) & lower('ABC')").as_deref(), Some("ÉTÉabc"));
        assert_eq!(text("left(summary, 5)").as_deref(), Some("Login"));
        assert_eq!(text("left(summary, -1)"), None);
        assert_eq!(
            text("hours & ' ' & note & (' ' & ' ') & 'x'").as_deref(),
            Some("Été  x")
        );
        assert_eq!(text("' ' & hours"), None, "blank once stored");
        assert_eq!(text(r#"'it\'s "so"'"#).as_deref(), Some("it's \"so\""));
        assert_eq!(
            text("'2027-01-01'").as_deref(),
            Some("2027-01-01"),
            "still a text"
        );
        assert_eq!(num("length(note)"), Some(3.0));
        assert!(yes("contains(summary, 'LOGIN')") && !yes("contains(summary, '')"));
        assert_eq!(
            string("note & '\n' & note", Kind::ShortText).as_deref(),
            Some("Été Été"),
            "on one line"
        );
    }

    #[test]
    fn numbers_are_rounded_half_away_from_zero() {
        assert_eq!(num("round(2.5)"), Some(3.0));
        assert_eq!(num("round(-2.5)"), Some(-3.0));
        assert_eq!(num("round(1.005, 2)"), Some(1.01));
        assert_eq!(num("floor(-1.5) + ceil(1.2) + abs(-3)"), Some(3.0));
        assert_eq!(num("min(points, hours, 2)"), Some(2.0), "the empty ones aside");
        assert_eq!(num("min(hours)"), None);
        // To the decimals of the field, none by default.
        let ticket_fields = BTreeMap::new();
        let ticket = Ticket {
            summary: "",
            priority: "",
            start: None,
            due: None,
            fields: &ticket_fields,
        };
        let formula = Formula::read("7 / 2", Kind::Number, &Names::new()).unwrap();
        assert_eq!(formula.value(&ticket, Kind::Number, &NONE), Value::Number(4.0));
    }

    #[test]
    fn a_field_of_another_type_can_only_be_empty_or_not() {
        assert!(yes("isEmpty(owner)") && !yes("isEmpty(tags)") && !yes("isEmpty(points)"));
        for formula in ["owner = 'x'", "if(ok, owner, 1)", "max(owner)", "'a' & tags"] {
            assert_eq!(
                refused(formula, Kind::Number).0,
                Reason::UnsupportedField,
                "{formula}"
            );
        }
        assert_eq!(
            refused("owner", Kind::ShortText),
            (Reason::UnsupportedField, 0, 5)
        );
    }

    #[test]
    fn errors_say_what_and_where() {
        let number = |text| refused(text, Kind::Number);
        assert_eq!(number("  "), (Reason::Required, 0, 0));
        assert_eq!(number("1 + "), (Reason::Syntax, 4, 0));
        assert_eq!(number("1 2"), (Reason::Syntax, 2, 1));
        assert_eq!(number("(1"), (Reason::Syntax, 2, 0));
        assert_eq!(number("1 # 2"), (Reason::Syntax, 2, 1));
        assert_eq!(number("1.2.3"), (Reason::Syntax, 0, 5));
        assert_eq!(number("1."), (Reason::Syntax, 0, 2));
        assert_eq!(number("'abc"), (Reason::Syntax, 0, 4));
        assert_eq!(number("1 + and"), (Reason::Syntax, 4, 3));
        assert_eq!(number("1 + nothing"), (Reason::UnknownField, 4, 7));
        assert_eq!(number("sqrt(4)"), (Reason::UnknownFunction, 0, 4));
        assert_eq!(number("1 + abs(1, 2)"), (Reason::Arguments, 4, 9));
        assert_eq!(number("min()"), (Reason::Arguments, 0, 5));
        assert_eq!(number("1 + 'été'"), (Reason::TypeMismatch, 4, 5));
        assert_eq!(number("if(1, 2, 3)"), (Reason::TypeMismatch, 3, 1));
        assert_eq!(number("if(ok, 2, 'a')"), (Reason::TypeMismatch, 10, 3));
        assert_eq!(number("start + due"), (Reason::TypeMismatch, 8, 3));
        assert_eq!(number("1 - due"), (Reason::TypeMismatch, 4, 3));
        assert_eq!(number("max('a')"), (Reason::TypeMismatch, 4, 3));
        assert_eq!(refused("ok < true", Kind::Checkbox), (Reason::TypeMismatch, 0, 2));
        assert_eq!(refused("ok & 'a'", Kind::ShortText), (Reason::TypeMismatch, 0, 2));
        assert_eq!(number("due"), (Reason::ResultType, 0, 3));
        assert_eq!(number("empty"), (Reason::ResultType, 0, 5), "always empty");
        assert_eq!(refused("note", Kind::RichText), (Reason::ResultType, 0, 4));
    }

    #[test]
    fn length_and_nesting_are_bounded() {
        let long = format!("1{}", " + 1".repeat(MAX_CHARS / 4));
        assert_eq!(refused(&long, Kind::Number).0, Reason::TooLong);
        let longest = format!("1{}", "+1".repeat((MAX_CHARS - 1) / 2));
        assert_eq!(num(&longest), Some(500.0));
        let deep = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
        assert_eq!(num(&deep(MAX_NESTING)), Some(1.0));
        assert_eq!(refused(&deep(MAX_NESTING + 1), Kind::Number).0, Reason::TooDeep);
        assert_eq!(
            refused(&format!("{}1", "-".repeat(500)), Kind::Number).0,
            Reason::TooDeep
        );
    }

    fn calculated<'a>(id: u128, key: &'a str, formula: &'a str) -> FieldRef<'a> {
        FieldRef {
            formula: Some(formula),
            ..field(id, key, Kind::Number)
        }
    }

    #[test]
    fn calculated_fields_read_one_another_in_order() {
        let mut all = fields();
        all.extend([
            calculated(10, "total", "double + 1"),
            calculated(11, "double", "points * 2"),
            calculated(12, "broken", "unknown + 1"),
            calculated(13, "after_broken", "ifEmpty(broken, 7)"),
        ]);
        let (plan, errors) = Plan::of(&all);
        assert_eq!(errors.keys().copied().collect::<Vec<_>>(), [12]);
        let mut stored = values();
        // A stale value is no input.
        stored.insert(11, Value::Number(99.0));
        let ticket = Ticket {
            summary: "",
            priority: "",
            start: None,
            due: None,
            fields: &stored,
        };
        let all_types = plan.compute(&ticket, |_| true);
        assert_eq!(all_types.get(&10), Some(&Value::Number(11.0)));
        assert_eq!(all_types.get(&11), Some(&Value::Number(10.0)));
        assert_eq!(all_types.get(&13), Some(&Value::Number(7.0)));
        // `double` is not of this type: `total` finds it empty.
        let some = plan.compute(&ticket, |id| id != 11);
        assert_eq!(some.get(&10), Some(&Value::Null));
        assert!(!some.contains_key(&11));
    }

    #[test]
    fn a_formula_never_depends_on_itself() {
        let all = [
            calculated(1, "alone", "alone + 1"),
            calculated(2, "a", "b"),
            calculated(3, "b", "c * 2"),
            calculated(4, "c", "a"),
            calculated(5, "reader", "ifEmpty(a, 3)"),
        ];
        let (plan, errors) = Plan::of(&all);
        assert_eq!(errors.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert!(errors.values().all(|e| e.reason == Reason::Cycle));
        assert_eq!(errors[&1].length, 9);
        let stored = BTreeMap::new();
        let ticket = Ticket {
            summary: "",
            priority: "",
            start: None,
            due: None,
            fields: &stored,
        };
        assert_eq!(
            plan.compute(&ticket, |_| true),
            BTreeMap::from([(5, Value::Number(3.0))])
        );
    }
}
