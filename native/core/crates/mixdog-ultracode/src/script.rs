//! A script before it runs: its text, its `meta`, and what is wrong with it.

use std::collections::HashSet;
use std::fmt;
use std::ops::ControlFlow;
use std::sync::Arc;

use boa_engine::ast::Declaration;
use boa_engine::ast::Expression;
use boa_engine::ast::Spanned;
use boa_engine::ast::Statement;
use boa_engine::ast::StatementListItem;
use boa_engine::ast::declaration::Binding;
use boa_engine::ast::declaration::LexicalDeclaration;
use boa_engine::ast::expression::ImportCall;
use boa_engine::ast::expression::literal::LiteralKind;
use boa_engine::ast::expression::literal::PropertyDefinition;
use boa_engine::ast::expression::literal::TemplateElement;
use boa_engine::ast::expression::operator::unary::UnaryOp;
use boa_engine::ast::function::FunctionBody;
use boa_engine::ast::operations::lexically_declared_names;
use boa_engine::ast::property::PropertyName;
use boa_engine::ast::scope::Scope;
use boa_engine::ast::visitor::VisitWith;
use boa_engine::ast::visitor::Visitor;
use boa_engine::interner::Interner;
use boa_engine::interner::Sym;
use boa_engine::parser::Error as ParseError;
use boa_engine::parser::Parser;
use boa_engine::parser::Source;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;

use crate::child::Child;
use crate::child::Engine;
use crate::child::Heard;
use crate::depth;
use crate::wire::FromEngine;

/// The longest script, in bytes. With [`depth::too_deep`] it bounds the stack that parsing takes.
const LONGEST: usize = 200_000;

const SHAPE: &str = "export const meta = { name: '...', description: '...' }";

/// A script that can be run: its text, its `meta`, and the process that checked them and waits to run it.
pub struct Script {
    source: Arc<str>,
    meta: Meta,
    pub(crate) child: Child,
}

/// What a script says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub name: String,
    pub description: String,
    /// The phases it plans to go through, in order. `phase()` may name others.
    #[serde(default)]
    pub phases: Vec<Phase>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phase {
    pub title: String,
    #[serde(default)]
    pub detail: Option<String>,
}

/// Why a text is not a script, in one sentence for whoever wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptError {
    pub message: String,
    /// The line of the script it is about, from 1.
    pub line: Option<u32>,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ScriptError {}

fn wrong(line: impl Into<Option<u32>>, message: impl Into<String>) -> ScriptError {
    ScriptError { message: message.into(), line: line.into() }
}

impl Script {
    /// Checks `source` without running any of it, in the process that will run it. Dropping the script ends that process.
    pub async fn read(engine: &Engine, source: &str) -> Result<Script, ScriptError> {
        if source.len() > LONGEST {
            return Err(wrong(None, format!("the script has {} bytes, and at most {LONGEST} are read: hand long texts over in args", source.len())));
        }
        let mut child = Child::start(engine, source).await.map_err(|error| wrong(None, format!("the process of the script could not be started: {error}")))?;
        let failed = |why: &dyn fmt::Display| wrong(None, format!("the script could not be read: {why}"));
        let heard = mixdog_rt::time::timeout(child.silence, child.hear()).await;
        match heard {
            Ok(Heard::Said(FromEngine::Script(Ok(meta)))) => Ok(Script { source: source.into(), meta, child }),
            Ok(Heard::Said(FromEngine::Script(Err(error)))) => Err(error),
            Ok(Heard::Gone) => Err(failed(&child.fate().await)),
            Ok(Heard::Broke(why)) => Err(failed(&why)),
            Ok(Heard::Said(_)) => Err(failed(&"its process said something else")),
            Err(_) => Err(failed(&"its process did not answer")),
        }
    }

    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    /// The text as it was read.
    pub fn source(&self) -> &str {
        &self.source
    }
}

/// What a script says of itself, and what the engine runs of it: the body as an async function that is called at once. Its lines are
/// the script's lines.
pub(crate) fn check(source: &str) -> Result<(Meta, String), ScriptError> {
    let export = find_meta(source)?;
    if let Some(line) = depth::too_deep(source) {
        return Err(wrong(line, "the script nests too deep here: close its brackets, end statements with a semicolon, or split a long expression"));
    }
    let body = without_export(source, export);
    let program = program(&body);
    let meta = parse(&body, &program)?;
    Ok((meta, program))
}

fn program(body: &str) -> String {
    format!("(async () => {{{body}\n}})()")
}

/// Where the function of [`program`] starts, as a line and a column of a stack trace.
pub(crate) const PROGRAM_START: (u32, u32) = (1, 14);

/// `source` with the word `export` blanked, which no function body may hold. Nothing else moves.
fn without_export(source: &str, export: usize) -> String {
    let after = export + "export".len();
    format!("{}      {}", &source[..export], &source[after..])
}

/// Where `export const meta =` starts, which must be the first thing in the script.
fn find_meta(source: &str) -> Result<usize, ScriptError> {
    let start = skip_blank(source, 0);
    let mut at = start;
    for word in ["export", "const", "meta"] {
        at = skip_blank(source, at);
        let found: String = source[at..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$')).collect();
        if found != word {
            return Err(wrong(line_of(source, start), format!("a script begins with `{SHAPE}`")));
        }
        at += word.len();
    }
    at = skip_blank(source, at);
    if source[at..].starts_with(':') {
        return Err(wrong(line_of(source, at), "a script is plain JavaScript: take the type off `meta`"));
    }
    if !source[at..].starts_with('=') {
        return Err(wrong(line_of(source, start), format!("a script begins with `{SHAPE}`")));
    }
    Ok(start)
}

/// The place after the white space and comments at `at`.
fn skip_blank(source: &str, mut at: usize) -> usize {
    loop {
        let rest = &source[at..];
        let text = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        at += rest.len() - text.len();
        let length = if text.starts_with("//") {
            text.find('\n')
        } else if text.starts_with("/*") {
            text.find("*/").map(|end| end + 2)
        } else {
            return at;
        };
        match length {
            Some(length) => at += length,
            None => return source.len(),
        }
    }
}

fn line_of(source: &str, at: usize) -> u32 {
    source[..at].matches('\n').count() as u32 + 1
}

/// Parses `program`, which is what the engine will run of `body`, and reads `meta` from its first statement.
fn parse(body: &str, program: &str) -> Result<Meta, ScriptError> {
    let mut interner = Interner::default();
    let mut parser = Parser::new(Source::from_bytes(program.as_bytes()));
    // A file with an `export` is a module, and modules are strict.
    parser.set_strict();
    let parsed = parser.parse_script(&Scope::new_global(), &mut interner).map_err(|error| explain(&error, body))?;
    let parsed = only_function(&parsed).ok_or_else(|| wrong(None, "syntax error: a closing bracket ends the script before its end"))?;
    let meta = read_meta(parsed, &interner)?;
    if let ControlFlow::Break(line) = parsed.visit_with(&mut FindImport) {
        return Err(wrong(line, "a script cannot import anything: it reaches the world only through its agents"));
    }
    // Boa looks for a name that is declared twice in a script, a module and a block, but not in the body of a function.
    let mut names = HashSet::new();
    for name in lexically_declared_names(parsed) {
        if !names.insert(name) {
            return Err(wrong(None, format!("syntax error: `{}` is declared twice", resolve(name, &interner))));
        }
    }
    Ok(meta)
}

/// The body of the one function [`program`] wrote, and `None` when a script closed it and went on outside.
fn only_function(program: &boa_engine::ast::Script) -> Option<&FunctionBody> {
    let [StatementListItem::Statement(statement)] = program.statements().statements() else { return None };
    let Statement::Expression(Expression::Call(call)) = &**statement else { return None };
    let Expression::Parenthesized(function) = call.function() else { return None };
    match function.expression() {
        Expression::AsyncArrowFunction(function) => Some(function.body()),
        _ => None,
    }
}

struct FindImport;

impl<'ast> Visitor<'ast> for FindImport {
    type BreakTy = u32;

    fn visit_import_call(&mut self, call: &'ast ImportCall) -> ControlFlow<u32> {
        ControlFlow::Break(call.span().start().line_number())
    }
}

/// What the parser found, with the reasons it cannot know.
fn explain(error: &ParseError, body: &str) -> ScriptError {
    let line = match error {
        ParseError::Expected { span, .. } | ParseError::Unexpected { span, .. } => Some(span.start().line_number()),
        ParseError::General { position, .. } => Some(position.line_number()),
        ParseError::Lex { err: boa_engine::parser::lexer::Error::Syntax(_, position) } => Some(position.line_number()),
        _ => None,
    };
    // Past the last line is what [`program`] put there.
    let lines = body.matches('\n').count() as u32 + 1;
    if matches!(error, ParseError::AbruptEnd) || line.is_some_and(|line| line > lines) {
        let last = body.trim_end().matches('\n').count() as u32 + 1;
        return wrong(last, "the script ends in the middle of something: a bracket or a quote is not closed");
    }
    let text = error.to_string();
    let found = text.rfind(" at line ").map_or(text.as_str(), |end| &text[..end]);
    let at = line.and_then(|line| body.lines().nth(line as usize - 1)).unwrap_or_default().trim();
    let why = if at.starts_with("import ") || at.starts_with("import{") || at.starts_with("import*") {
        ". A script cannot import anything: it reaches the world only through its agents"
    } else if at.starts_with("export ") {
        ". Only `meta` is exported, and the result is what the script returns"
    } else if is_typescript(at) {
        ". A script is plain JavaScript: take TypeScript's type annotations out"
    } else {
        ""
    };
    wrong(line, format!("syntax error: {found}{why}"))
}

/// Whether a line that JavaScript refused reads as TypeScript.
fn is_typescript(line: &str) -> bool {
    const TYPES: [&str; 13] =
        ["string", "number", "boolean", "any", "unknown", "void", "never", "object", "null", "undefined", "Promise<", "Record<", "Array<"];
    let annotated = line.match_indices(':').any(|(at, _)| {
        let named = line[at + 1..].trim_start();
        TYPES.iter().any(|name| named.starts_with(name)) || named.starts_with(|c: char| c.is_ascii_uppercase()) || line[..at].ends_with([')', '?'])
    });
    ["interface ", "type ", "enum ", "declare ", "namespace "].iter().any(|word| line.starts_with(word))
        || line.contains(" as ")
        || line.contains(" satisfies ")
        || line.contains("<{")
        || annotated
}

/// `meta` from the first statement of the body, which [`find_meta`] made sure is its declaration.
fn read_meta(body: &FunctionBody, interner: &Interner) -> Result<Meta, ScriptError> {
    let shape = || wrong(None, format!("a script begins with `{SHAPE}`"));
    let Some(StatementListItem::Declaration(first)) = body.statements().first() else { return Err(shape()) };
    let Declaration::Lexical(LexicalDeclaration::Const(list)) = &**first else { return Err(shape()) };
    let [variable] = list.as_ref() else { return Err(wrong(None, "`meta` is declared alone: give the other constants a statement of their own")) };
    let (Binding::Identifier(_), Some(value)) = (variable.binding(), variable.init()) else { return Err(shape()) };
    let line = value.span().start().line_number();
    let meta = literal(value, interner)?;
    let Value::Object(meta) = meta else { return Err(wrong(line, format!("`meta` is an object: `{SHAPE}`"))) };
    let text = |of: &Map<String, Value>, key: &str, whose: &str| match of.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
        Some(Value::String(_)) => Err(wrong(line, format!("{whose}.{key} is empty"))),
        Some(_) => Err(wrong(line, format!("{whose}.{key} must be a string"))),
        None => Err(wrong(line, format!("{whose}.{key} is missing: `{SHAPE}`"))),
    };
    let phases = match meta.get("phases") {
        None => Vec::new(),
        Some(Value::Array(phases)) => phases
            .iter()
            .enumerate()
            .map(|(at, phase)| {
                let whose = format!("meta.phases[{at}]");
                let Value::Object(phase) = phase else { return Err(wrong(line, format!("{whose} must be an object: `{{ title: '...', detail: '...' }}`"))) };
                let title = text(phase, "title", &whose).map_err(|mut error| {
                    error.message = error.message.replace(SHAPE, "{ title: '...', detail: '...' }");
                    error
                })?;
                let detail = if phase.contains_key("detail") { Some(text(phase, "detail", &whose)?) } else { None };
                Ok(Phase { title, detail })
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(wrong(line, "meta.phases must be an array: `phases: [{ title: '...', detail: '...' }]`")),
    };
    Ok(Meta { name: text(&meta, "name", "meta")?, description: text(&meta, "description", "meta")?, phases })
}

/// The value of an expression that is a pure literal.
fn literal(expression: &Expression, interner: &Interner) -> Result<Value, ScriptError> {
    let line = expression.span().start().line_number();
    let pure = |what: &str| wrong(line, format!("`meta` is read without running the script, so it must be a pure literal, and this is {what}"));
    Ok(match expression {
        Expression::Literal(value) => match value.kind() {
            LiteralKind::String(text) => Value::String(resolve(*text, interner)),
            LiteralKind::Int(number) => Value::from(*number),
            LiteralKind::Num(number) => Value::from(*number),
            LiteralKind::Bool(value) => Value::from(*value),
            LiteralKind::Null => Value::Null,
            LiteralKind::BigInt(_) => return Err(pure("a BigInt")),
            LiteralKind::Undefined => return Err(pure("undefined")),
        },
        Expression::TemplateLiteral(template) => {
            let mut text = String::new();
            for element in template.elements() {
                match element {
                    TemplateElement::String(part) => text.push_str(&resolve(*part, interner)),
                    TemplateElement::Expr(_) => return Err(pure("a template with ${...}")),
                }
            }
            Value::String(text)
        }
        Expression::ArrayLiteral(items) => {
            let items = items.as_ref().iter().map(|item| item.as_ref().map_or_else(|| Err(pure("an array with a hole")), |item| literal(item, interner)));
            Value::Array(items.collect::<Result<_, _>>()?)
        }
        Expression::ObjectLiteral(object) => {
            let mut fields = Map::new();
            for property in object.properties() {
                let (name, value) = match property {
                    PropertyDefinition::Property(PropertyName::Literal(name), value) => (name, value),
                    PropertyDefinition::Property(PropertyName::Computed(_), _) => return Err(pure("an object with a computed key")),
                    PropertyDefinition::IdentifierReference(name) | PropertyDefinition::CoverInitializedName(name, _) => {
                        return Err(pure(&format!("an object with the variable `{}`", resolve(name.sym(), interner))));
                    }
                    PropertyDefinition::MethodDefinition(_) => return Err(pure("an object with a function")),
                    PropertyDefinition::SpreadObject(_) => return Err(pure("an object with a spread")),
                };
                fields.insert(resolve(name.sym(), interner), literal(value, interner)?);
            }
            Value::Object(fields)
        }
        Expression::Unary(unary) if unary.op() == UnaryOp::Minus => match literal(unary.target(), interner)?.as_f64() {
            Some(number) => Value::from(-number),
            None => return Err(pure("a calculation")),
        },
        Expression::Parenthesized(inner) => literal(inner.expression(), interner)?,
        Expression::Identifier(name) => return Err(pure(&format!("the variable `{}`", resolve(name.sym(), interner)))),
        Expression::Call(_) | Expression::New(_) | Expression::TaggedTemplate(_) | Expression::Optional(_) => return Err(pure("a call")),
        Expression::Spread(_) => return Err(pure("a spread")),
        Expression::Binary(_) | Expression::Unary(_) | Expression::Conditional(_) => return Err(pure("a calculation: write the result")),
        Expression::FunctionExpression(_) | Expression::ArrowFunction(_) | Expression::AsyncArrowFunction(_) | Expression::AsyncFunctionExpression(_) => {
            return Err(pure("a function"));
        }
        _ => return Err(pure("an expression")),
    })
}

fn resolve(name: Sym, interner: &Interner) -> String {
    String::from_utf16_lossy(interner.resolve_expect(name).utf16())
}
