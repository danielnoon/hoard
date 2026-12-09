//! A checked query to SQL: a condition over `items` and the values it binds. No value
//! from the query is ever written into the SQL text; each is a parameter. Every condition
//! is 0 or 1, never NULL, so that a negation includes the items with no value.

use rusqlite::types::Value;

use super::validate::{Checked, Is, Leaf, Of, Test};
use super::values::Num;
use crate::{collections, tags};

/// Binds `value` as the next of `parameters` and answers its placeholder.
pub fn bind(parameters: &mut Vec<Value>, value: Value) -> String {
    parameters.push(value);
    format!("?{}", parameters.len())
}

/// The condition `checked` is, over `items`, binding its values after those already in
/// `parameters`.
pub fn condition(checked: &Checked, parameters: &mut Vec<Value>) -> String {
    match checked {
        Checked::All(children) => balanced(children, "AND", parameters),
        Checked::Any(children) => balanced(children, "OR", parameters),
        Checked::Not(operand) => format!("NOT ({})", condition(operand, parameters)),
        Checked::Leaf(leaf) => self::leaf(leaf, parameters),
    }
}

/// The children joined by `operator` as a balanced tree, so that a long list of terms
/// nests only as deep as its logarithm: SQLite limits an expression's depth.
fn balanced(children: &[Checked], operator: &str, parameters: &mut Vec<Value>) -> String {
    if let [one] = children {
        return condition(one, parameters);
    }
    let (left, right) = children.split_at(children.len() / 2);
    let left = balanced(left, operator, parameters);
    let right = balanced(right, operator, parameters);
    format!("({left} {operator} {right})")
}

fn leaf(leaf: &Leaf, parameters: &mut Vec<Value>) -> String {
    match leaf {
        Leaf::Tag(tag) => tags::carries_sql("items.id", &bind(parameters, Value::Integer(*tag))),
        Leaf::In(collection) => {
            collections::holds_sql("items.id", &bind(parameters, Value::Integer(*collection)))
        }
        Leaf::Words(query) => format!(
            "items.rowid IN (SELECT rowid FROM item_text WHERE item_text MATCH {})",
            bind(parameters, Value::Text(query.clone()))
        ),
        Leaf::Is(Is::Inbox) => "items.inbox = 1".into(),
        Leaf::Is(Is::Sensitive) => "items.sensitive = 1".into(),
        Leaf::Is(Is::Untagged) => {
            "NOT EXISTS (SELECT 1 FROM item_tags WHERE item_tags.item_id = items.id)".into()
        }
        Leaf::Value {
            of: Of::Field { id, column },
            test,
        } => {
            let row = format!(
                "SELECT 1 FROM item_fields WHERE item_fields.item_id = items.id \
                 AND item_fields.field_id = {}",
                bind(parameters, Value::Integer(*id))
            );
            match test {
                Test::Empty => format!("NOT EXISTS ({row})"),
                test => format!(
                    "EXISTS ({row} AND {})",
                    self::test(&format!("item_fields.{column}"), test, parameters)
                ),
            }
        }
        Leaf::Value { of, test } => match test {
            Test::Empty => format!("{} IS NULL", value_sql(*of)),
            // A comparison with NULL is NULL: no value passes no test.
            test => format!(
                "coalesce({}, 0)",
                self::test(&value_sql(*of), test, parameters)
            ),
        },
    }
}

/// The item's value for `of`, which is not a custom field's.
fn value_sql(of: Of) -> String {
    const FIRST_VERSION: &str = "FROM pages JOIN versions \
         ON versions.page_id = pages.id AND versions.is_default = 1";
    match of {
        Of::Item(column) => format!("items.{column}"),
        Of::FirstVersion(column) => format!(
            "(SELECT versions.{column} {FIRST_VERSION} \
             WHERE pages.item_id = items.id ORDER BY pages.position LIMIT 1)"
        ),
        Of::Size => format!(
            "(SELECT blobs.size {FIRST_VERSION} JOIN blobs ON blobs.id = versions.blob_id \
             WHERE pages.item_id = items.id ORDER BY pages.position LIMIT 1)"
        ),
        Of::Pages => "(SELECT count(*) FROM pages WHERE pages.item_id = items.id)".into(),
        Of::Field { .. } => unreachable!("a custom field's value is matched in its own row"),
    }
}

/// `value` passes `test`. NULL when `value` is.
fn test(value: &str, test: &Test, parameters: &mut Vec<Value>) -> String {
    match test {
        Test::Empty => format!("{value} IS NULL"),
        Test::Contains(needle) => format!(
            "instr(hoard_fold({value}), {}) > 0",
            bind(parameters, Value::Text(needle.clone()))
        ),
        Test::Equals(equal) => format!("{value} = {}", bind(parameters, equal.clone())),
        Test::Within { low, high } => {
            let mut parts = Vec::new();
            if let Some((low, included)) = low {
                let operator = if *included { ">=" } else { ">" };
                parts.push(format!(
                    "{value} {operator} {}",
                    bind(parameters, number(*low))
                ));
            }
            if let Some((high, included)) = high {
                let operator = if *included { "<=" } else { "<" };
                parts.push(format!(
                    "{value} {operator} {}",
                    bind(parameters, number(*high))
                ));
            }
            if parts.is_empty() {
                // Validation never leaves both ends open; were it to, all values pass.
                return format!("{value} IS NOT NULL");
            }
            format!("({})", parts.join(" AND "))
        }
    }
}

fn number(number: Num) -> Value {
    match number {
        Num::Int(value) => Value::Integer(value),
        Num::Real(value) => Value::Real(value),
    }
}
