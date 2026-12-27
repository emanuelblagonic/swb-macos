//! The parser of `XPath` expressions (`XPath` 1.0 sections 2 and 3): a lexer
//! with the rules of section 3.7 that tell operators from names, and a
//! recursive descent parser with a limited depth.

use super::{
    Axis, Comparison, Error, Expr, FUNCTIONS, Function, Operator, Path, Start, Step, Test,
};

/// The longest expression in bytes, and the deepest nesting of
/// parentheses, predicates, arguments and signs: the recursion of the
/// parser.
const MAX_BYTES: usize = 1 << 20;
const MAX_DEPTH: usize = 128;
/// The most levels of a tree. The evaluation, `Drop` and `Clone` recurse
/// into it, and a chain of left-associative operators has a level for each
/// operator without any nesting.
pub(super) const MAX_HEIGHT: usize = 256;
/// The most tokens of a text, and the most expressions and steps of a tree.
const MAX_TOKENS: usize = 200_000;
const MAX_NODES: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// `(`, `)`, `[`, `]`, `.`, `..`, `@`, `,`, `::`, `/`, `//`, `|`, `+`,
    /// `-`, `=`, `!=`, `<`, `<=`, `>`, `>=`, and the operators `*`, `and`,
    /// `or`, `div` and `mod`.
    Mark(&'static str),
    Literal(String),
    Number(f64),
    /// `*` as a name test.
    Star,
    /// `prefix:*`.
    PrefixStar(String),
    Name(Option<String>, String),
    Variable,
}

const MARKS: [&str; 20] = [
    "::", "//", "..", "!=", "<=", ">=", "(", ")", "[", "]", ".", "@", ",", "/", "|", "+", "-", "=",
    "<", ">",
];

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// The length of the `NCName` at the start of `text`.
fn name_length(text: &str) -> usize {
    let mut chars = text.char_indices();
    if !chars
        .next()
        .is_some_and(|(_, c)| c.is_alphabetic() || c == '_')
    {
        return 0;
    }
    chars
        .find(|&(_, c)| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '\u{b7}')))
        .map_or(text.len(), |(i, _)| i)
}

fn split_name(text: &str) -> Option<(&str, &str)> {
    let length = name_length(text);
    (length > 0).then(|| text.split_at(length))
}

/// The tokens of `text`, and the syntax error that ended the text early. The
/// parser meets that error only after the tokens before it, so a prefix
/// without a namespace before it is the error that the caller gets (measured:
/// `a:b:c` is a `NamespaceError`).
fn tokens(text: &str) -> Result<(Vec<Token>, Option<Error>), Error> {
    let mut out = Vec::new();
    match lex(text, &mut out) {
        Ok(()) => Ok((out, None)),
        Err(Error::Syntax) => Ok((out, Some(Error::Syntax))),
        Err(error) => Err(error),
    }
}

/// Appends the tokens of `text` to `out` up to the first error.
fn lex(text: &str, out: &mut Vec<Token>) -> Result<(), Error> {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(is_space);
        let Some(first) = rest.chars().next() else {
            return Ok(());
        };
        if out.len() >= MAX_TOKENS {
            return Err(Error::TooComplex);
        }
        // Section 3.7: after an operand, `*` and a name are operators.
        let operand = !matches!(
            out.last(),
            None | Some(Token::Mark(
                "@" | "::"
                    | "("
                    | "["
                    | ","
                    | "and"
                    | "or"
                    | "mod"
                    | "div"
                    | "*"
                    | "/"
                    | "//"
                    | "|"
                    | "+"
                    | "-"
                    | "="
                    | "!="
                    | "<"
                    | "<="
                    | ">"
                    | ">="
            ))
        );
        let after = rest.get(1..).unwrap_or_default();
        if first == '"' || first == '\'' {
            let (literal, next) = after.split_once(first).ok_or(Error::Syntax)?;
            out.push(Token::Literal(literal.to_owned()));
            rest = next;
        } else if first.is_ascii_digit()
            || (first == '.' && after.starts_with(|c: char| c.is_ascii_digit()))
        {
            let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let mut end = digits(rest);
            if rest.get(end..).is_some_and(|r| r.starts_with('.')) {
                end += 1 + digits(rest.get(end + 1..).unwrap_or_default());
            }
            let (number, next) = rest.split_at(end);
            out.push(Token::Number(number.parse().map_err(|_| Error::Syntax)?));
            rest = next;
        } else if first == '*' {
            out.push(if operand {
                Token::Mark("*")
            } else {
                Token::Star
            });
            rest = after;
        } else if first == '$' {
            let (_, next) = split_name(after).ok_or(Error::Syntax)?;
            out.push(Token::Variable);
            rest = next;
        } else if let Some((name, next)) = split_name(rest) {
            let operator = ["and", "or", "mod", "div"].into_iter().find(|o| *o == name);
            rest = next;
            if operand {
                out.push(Token::Mark(operator.ok_or(Error::Syntax)?));
                continue;
            }
            let qualified = next.strip_prefix(':').filter(|n| !n.starts_with(':'));
            let Some(local) = qualified else {
                out.push(Token::Name(None, name.to_owned()));
                continue;
            };
            if let Some(next) = local.strip_prefix('*') {
                out.push(Token::PrefixStar(name.to_owned()));
                rest = next;
            } else {
                let (local, next) = split_name(local).ok_or(Error::Syntax)?;
                out.push(Token::Name(Some(name.to_owned()), local.to_owned()));
                rest = next;
            }
        } else {
            let mark = MARKS.into_iter().find(|m| rest.starts_with(m));
            let mark = mark.ok_or(Error::Syntax)?;
            out.push(Token::Mark(mark));
            rest = rest.get(mark.len()..).unwrap_or_default();
        }
    }
}

struct Parser<'a> {
    tokens: Vec<Token>,
    /// The syntax error that ended the tokens early (see [`tokens`]).
    lexical: Option<Error>,
    at: usize,
    depth: usize,
    /// The levels of the expression, the list of predicates or the list of
    /// steps that a method just returned. Each method that makes an
    /// expression goes through [`Parser::node`], so no part of a tree is
    /// ever higher than [`MAX_HEIGHT`], also when a later error drops it.
    height: usize,
    /// The expressions and steps made so far.
    nodes: usize,
    /// The bytes of the namespaces that the resolver gave.
    names: usize,
    resolve: &'a mut dyn FnMut(&str) -> Option<String>,
}

pub(super) fn parse(
    text: &str,
    resolve: &mut dyn FnMut(&str) -> Option<String>,
) -> Result<Expr, Error> {
    if text.len() > MAX_BYTES {
        return Err(Error::TooComplex);
    }
    let (tokens, lexical) = tokens(text)?;
    let mut parser = Parser {
        tokens,
        lexical,
        at: 0,
        depth: 0,
        height: 0,
        nodes: 0,
        names: 0,
        resolve,
    };
    let expr = parser.expr()?;
    if parser.at < parser.tokens.len() || parser.lexical.is_some() {
        return Err(Error::Syntax);
    }
    Ok(expr)
}

fn descendants() -> Step {
    Step {
        axis: Axis::DescendantOrSelf,
        test: Test::Any,
        predicates: Vec::new(),
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn is(&self, mark: &str) -> bool {
        matches!(self.peek(), Some(Token::Mark(m)) if *m == mark)
    }

    fn eat(&mut self, mark: &str) -> bool {
        let is = self.is(mark);
        self.at += usize::from(is);
        is
    }

    fn expect(&mut self, mark: &str) -> Result<(), Error> {
        self.eat(mark).then_some(()).ok_or(Error::Syntax)
    }

    /// Runs `f` one level deeper.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth >= MAX_DEPTH {
            return Err(Error::TooComplex);
        }
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        result
    }

    /// Counts a new expression or step over parts of `below` levels, which
    /// is what the parser returns next.
    fn node(&mut self, below: usize) -> Result<(), Error> {
        self.nodes += 1;
        self.height = below + 1;
        if self.nodes > MAX_NODES || self.height > MAX_HEIGHT {
            return Err(Error::TooComplex);
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<Expr, Error> {
        self.nested(|p| p.list("or", |p| p.list("and", Self::equality, Expr::And), Expr::Or))
    }

    /// Operands between the operator `mark`: the operand itself if there is
    /// one, else `make` of all.
    fn list(
        &mut self,
        mark: &str,
        operand: impl Fn(&mut Self) -> Result<Expr, Error>,
        make: impl Fn(Vec<Expr>) -> Expr,
    ) -> Result<Expr, Error> {
        let first = operand(self)?;
        if !self.is(mark) {
            return Ok(first);
        }
        let mut below = self.height;
        let mut all = vec![first];
        while self.eat(mark) {
            all.push(operand(self)?);
            below = below.max(self.height);
        }
        self.node(below)?;
        Ok(make(all))
    }

    /// Left-associative binary operators: each one is a level of the tree
    /// over the operators to its left.
    fn binary<O: Copy>(
        &mut self,
        operators: &[(&str, O)],
        operand: fn(&mut Self) -> Result<Expr, Error>,
        make: fn(O, Box<(Expr, Expr)>) -> Expr,
    ) -> Result<Expr, Error> {
        let mut left = operand(self)?;
        let mut height = self.height;
        while let Some(&(_, operator)) = operators.iter().find(|(mark, _)| self.is(mark)) {
            self.at += 1;
            let right = operand(self)?;
            self.node(height.max(self.height))?;
            height = self.height;
            left = make(operator, Box::new((left, right)));
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Expr, Error> {
        let operators = [("=", Comparison::Equal), ("!=", Comparison::NotEqual)];
        self.binary(&operators, Self::relational, Expr::Compare)
    }

    fn relational(&mut self) -> Result<Expr, Error> {
        let operators = [
            ("<", Comparison::Less),
            ("<=", Comparison::LessOrEqual),
            (">", Comparison::Greater),
            (">=", Comparison::GreaterOrEqual),
        ];
        self.binary(&operators, Self::additive, Expr::Compare)
    }

    fn additive(&mut self) -> Result<Expr, Error> {
        let operators = [("+", Operator::Add), ("-", Operator::Subtract)];
        self.binary(&operators, Self::multiplicative, Expr::Arithmetic)
    }

    fn multiplicative(&mut self) -> Result<Expr, Error> {
        let operators = [
            ("*", Operator::Multiply),
            ("div", Operator::Divide),
            ("mod", Operator::Modulo),
        ];
        self.binary(&operators, Self::unary, Expr::Arithmetic)
    }

    fn unary(&mut self) -> Result<Expr, Error> {
        if self.eat("-") {
            return self.nested(|p| {
                let inner = p.unary()?;
                p.node(p.height)?;
                Ok(Expr::Negate(Box::new(inner)))
            });
        }
        self.list("|", Self::path, Expr::Union)
    }

    fn path(&mut self) -> Result<Expr, Error> {
        if let Some(primary) = self.primary()? {
            let mut below = self.height;
            let predicates = self.predicates()?;
            below = below.max(self.height);
            if predicates.is_empty() && !self.is("/") && !self.is("//") {
                self.height = below;
                return Ok(primary);
            }
            let mut path = Path {
                start: Start::Filter(primary, predicates),
                steps: Vec::new(),
            };
            if self.is("//") || self.is("/") {
                if self.eat("//") {
                    path.steps.push(descendants());
                } else {
                    self.at += 1;
                }
                self.steps(&mut path.steps)?;
                below = below.max(self.height);
            }
            self.node(below)?;
            return Ok(Expr::Path(Box::new(path)));
        }
        let mut path = Path {
            start: Start::Context,
            steps: Vec::new(),
        };
        if self.eat("//") {
            path.start = Start::Root;
            path.steps.push(descendants());
        } else if self.eat("/") {
            path.start = Start::Root;
            let step = matches!(
                self.peek(),
                Some(
                    Token::Name(..)
                        | Token::Star
                        | Token::PrefixStar(_)
                        | Token::Mark("." | ".." | "@")
                )
            );
            if !step {
                self.node(0)?;
                return Ok(Expr::Path(Box::new(path)));
            }
        }
        self.steps(&mut path.steps)?;
        self.node(self.height)?;
        Ok(Expr::Path(Box::new(path)))
    }

    /// A primary expression, or `None` at the start of a location path.
    fn primary(&mut self) -> Result<Option<Expr>, Error> {
        let next_is_call = matches!(self.tokens.get(self.at + 1), Some(Token::Mark("(")));
        let expr = match self.peek() {
            Some(Token::Literal(text)) => Expr::String(text.clone()),
            Some(Token::Number(x)) => Expr::Number(*x),
            // No variables are ever bound.
            Some(Token::Variable) => Expr::String(String::new()),
            Some(Token::Mark("(")) => {
                self.at += 1;
                let inner = self.expr()?;
                self.expect(")")?;
                return Ok(Some(inner));
            }
            Some(Token::Name(prefix, name)) if next_is_call => {
                if prefix.is_none() && is_node_type(name) {
                    return Ok(None);
                }
                let known = FUNCTIONS
                    .iter()
                    .find(|(n, ..)| prefix.is_none() && n == name);
                let &(_, function, least, most) = known.ok_or(Error::Syntax)?;
                self.at += 2;
                return self.call(function, least, most).map(Some);
            }
            _ => return Ok(None),
        };
        self.at += 1;
        self.node(0)?;
        Ok(Some(expr))
    }

    fn call(&mut self, function: Function, least: usize, most: usize) -> Result<Expr, Error> {
        let mut arguments = Vec::new();
        let mut below = 0;
        if !self.eat(")") {
            loop {
                arguments.push(self.expr()?);
                below = below.max(self.height);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        if arguments.len() < least || arguments.len() > most {
            return Err(Error::Syntax);
        }
        self.node(below)?;
        Ok(Expr::Call(function, arguments))
    }

    fn predicates(&mut self) -> Result<Vec<Expr>, Error> {
        let mut out = Vec::new();
        let mut height = 0;
        while self.eat("[") {
            out.push(self.expr()?);
            height = height.max(self.height);
            self.expect("]")?;
        }
        self.height = height;
        Ok(out)
    }

    fn steps(&mut self, steps: &mut Vec<Step>) -> Result<(), Error> {
        let mut below = 0;
        loop {
            let step = self.step()?;
            // The step itself, and the one of a `//` after it.
            below = below.max(self.height);
            self.node(below)?;
            steps.push(step);
            if self.eat("//") {
                self.node(below)?;
                steps.push(descendants());
            } else if !self.eat("/") {
                merge_descendants(steps);
                return Ok(());
            }
        }
    }

    fn step(&mut self) -> Result<Step, Error> {
        self.height = 0;
        for (mark, axis) in [(".", Axis::Itself), ("..", Axis::Parent)] {
            if self.eat(mark) {
                return Ok(Step {
                    axis,
                    test: Test::Any,
                    predicates: Vec::new(),
                });
            }
        }
        let axis = if self.eat("@") {
            Axis::Attribute
        } else if let (Some(Token::Name(None, name)), Some(Token::Mark("::"))) =
            (self.peek(), self.tokens.get(self.at + 1))
        {
            let axis = axis(name).ok_or(Error::Syntax)?;
            self.at += 2;
            axis
        } else {
            Axis::Child
        };
        let (mut test, prefix) = self.test()?;
        let predicates = self.predicates()?;
        // The prefix of the test is resolved after the prefixes of its
        // predicates (measured: Chromium asks its resolver in that order).
        if let Some(prefix) = prefix {
            let namespace = self.namespace(&prefix)?;
            test = match test {
                Test::Name(_, name) => Test::Name(Some(namespace), name),
                _ => Test::InNamespace(namespace),
            };
        }
        Ok(Step {
            axis,
            test,
            predicates,
        })
    }

    /// The node test, and the prefix of its name that still needs a
    /// namespace.
    fn test(&mut self) -> Result<(Test, Option<String>), Error> {
        let token = self.peek().cloned().ok_or(Error::Syntax)?;
        self.at += 1;
        match token {
            Token::Star => Ok((Test::AnyName, None)),
            Token::PrefixStar(prefix) => Ok((Test::InNamespace(String::new()), Some(prefix))),
            Token::Name(None, name) if is_node_type(&name) && self.eat("(") => {
                let test = match &*name {
                    "node" => Test::Any,
                    "text" => Test::Text,
                    "comment" => Test::Comment,
                    _ => {
                        let target = match self.peek() {
                            Some(Token::Literal(target)) => Some(target.clone()),
                            _ => None,
                        };
                        self.at += usize::from(target.is_some());
                        Test::ProcessingInstruction(target)
                    }
                };
                self.expect(")")?;
                Ok((test, None))
            }
            Token::Name(None, name) => Ok((Test::Name(None, name), None)),
            Token::Name(Some(prefix), name) => Ok((Test::Name(None, name), Some(prefix))),
            _ => Err(Error::Syntax),
        }
    }

    fn namespace(&mut self, prefix: &str) -> Result<String, Error> {
        let name = (self.resolve)(prefix).ok_or(Error::Namespace)?;
        // Each use of a prefix has a copy.
        self.names += name.len();
        if self.names > MAX_BYTES {
            return Err(Error::TooComplex);
        }
        Ok(name)
    }
}

/// Replaces `descendant-or-self::node()/child::test[predicates]` by
/// `descendant::test[predicates]` where the predicates do not use the
/// position: the nodes are the same, and a step over many context nodes then
/// gives them in document order, as Chromium does (measured: `//*` is in
/// document order, not by level).
fn merge_descendants(steps: &mut Vec<Step>) {
    let mut merged = Vec::with_capacity(steps.len());
    let mut rest = std::mem::take(steps).into_iter().peekable();
    while let Some(step) = rest.next() {
        let any_descendants = step.axis == Axis::DescendantOrSelf
            && step.test == Test::Any
            && step.predicates.is_empty();
        let child_next = rest.peek().is_some_and(|next| {
            next.axis == Axis::Child && next.predicates.iter().all(|p| !uses_position(p))
        });
        if any_descendants
            && child_next
            && let Some(mut next) = rest.next()
        {
            next.axis = Axis::Descendant;
            merged.push(next);
        } else {
            merged.push(step);
        }
    }
    *steps = merged;
}

/// True if a predicate can be a number (then it compares with the position)
/// or calls `position()` or `last()` for its own context.
fn uses_position(predicate: &Expr) -> bool {
    let numeric = match predicate {
        Expr::Number(_) | Expr::Arithmetic(..) | Expr::Negate(_) => true,
        Expr::Call(function, _) => matches!(
            function,
            Function::Last
                | Function::Position
                | Function::Count
                | Function::StringLength
                | Function::Number
                | Function::Sum
                | Function::Floor
                | Function::Ceiling
                | Function::Round
        ),
        _ => false,
    };
    numeric || calls_position(predicate)
}

/// True if `expr` calls `position()` or `last()` outside the predicates of
/// its own steps (those have contexts of their own).
fn calls_position(expr: &Expr) -> bool {
    match expr {
        Expr::Call(Function::Position | Function::Last, _) => true,
        Expr::Call(_, arguments) => arguments.iter().any(calls_position),
        Expr::Or(list) | Expr::And(list) | Expr::Union(list) => list.iter().any(calls_position),
        Expr::Compare(_, sides) | Expr::Arithmetic(_, sides) => {
            calls_position(&sides.0) || calls_position(&sides.1)
        }
        Expr::Negate(inner) => calls_position(inner),
        Expr::Path(path) => match &path.start {
            Start::Filter(expr, _) => calls_position(expr),
            _ => false,
        },
        Expr::String(_) | Expr::Number(_) => false,
    }
}

fn is_node_type(name: &str) -> bool {
    matches!(name, "node" | "text" | "comment" | "processing-instruction")
}

fn axis(name: &str) -> Option<Axis> {
    Some(match name {
        "ancestor" => Axis::Ancestor,
        "ancestor-or-self" => Axis::AncestorOrSelf,
        "attribute" => Axis::Attribute,
        "child" => Axis::Child,
        "descendant" => Axis::Descendant,
        "descendant-or-self" => Axis::DescendantOrSelf,
        "following" => Axis::Following,
        "following-sibling" => Axis::FollowingSibling,
        "namespace" => Axis::Namespace,
        "parent" => Axis::Parent,
        "preceding" => Axis::Preceding,
        "preceding-sibling" => Axis::PrecedingSibling,
        "self" => Axis::Itself,
        _ => return None,
    })
}
