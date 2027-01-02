//! A checked query to SQL: a condition over `items` and the values it binds. No value
//! from the query is ever written into the SQL text; each is a parameter. Every condition
//! is 0 or 1, never NULL, so that a negation includes the items with no value.

use rusqlite::types::Value;

use std::collections::HashMap;

use super::validate::{Checked, Is, Leaf, Of, Subtree, Test};
use super::values::Num;

/// Binds `value` as the next of `parameters` and answers its placeholder.
pub fn bind(parameters: &mut Vec<Value>, value: Value) -> String {
    parameters.push(value);
    format!("?{}", parameters.len())
}

/// The condition `checked` is, over `items`, binding its values after those already in
/// `parameters`.
pub fn condition(checked: &Checked, parameters: &mut Vec<Value>) -> String {
    Compiler {
        parameters,
        subtrees: HashMap::new(),
    }
    .condition(checked)
}

struct Compiler<'p> {
    parameters: &'p mut Vec<Value>,
    /// The placeholder of each subtree bound so far, by whether a collection's and its
    /// ID: a tag named many times is bound once.
    subtrees: HashMap<(bool, i64), String>,
}

impl Compiler<'_> {
    fn bind(&mut self, value: Value) -> String {
        bind(self.parameters, value)
    }

    fn condition(&mut self, checked: &Checked) -> String {
        match checked {
            Checked::All(children) => self.balanced(children, "AND"),
            Checked::Any(children) => self.balanced(children, "OR"),
            Checked::Not(operand) => format!("NOT ({})", self.condition(operand)),
            Checked::Leaf(leaf) => self.leaf(leaf),
        }
    }

    /// The children joined by `operator` as a balanced tree, so that a long list of terms
    /// nests only as deep as its logarithm: SQLite limits an expression's depth.
    fn balanced(&mut self, children: &[Checked], operator: &str) -> String {
        if let [one] = children {
            return self.condition(one);
        }
        let (left, right) = children.split_at(children.len() / 2);
        let left = self.balanced(left, operator);
        let right = self.balanced(right, operator);
        format!("({left} {operator} {right})")
    }

    /// The placeholder of the subtree's members, a JSON array of IDs.
    fn subtree(&mut self, collection: bool, subtree: &Subtree) -> String {
        if let Some(placeholder) = self.subtrees.get(&(collection, subtree.id)) {
            return placeholder.clone();
        }
        let placeholder = self.bind(Value::Text(subtree.members.to_string()));
        self.subtrees
            .insert((collection, subtree.id), placeholder.clone());
        placeholder
    }

    fn leaf(&mut self, leaf: &Leaf) -> String {
        match leaf {
            // A plain subquery per term, never a recursive one: SQLite counts each
            // recursive query as nesting, and a few hundred of them exceed its limit.
            Leaf::Tag(subtree) => format!(
                "items.id IN (SELECT item_tags.item_id FROM item_tags \
                 WHERE item_tags.tag_id IN (SELECT value FROM json_each({})))",
                self.subtree(false, subtree)
            ),
            Leaf::In(subtree) => format!(
                "items.id IN (SELECT collection_items.item_id FROM collection_items \
                 WHERE collection_items.collection_id IN (SELECT value FROM json_each({})))",
                self.subtree(true, subtree)
            ),
            Leaf::Words(query) => format!(
                "items.text_key IN (SELECT rowid FROM item_text WHERE item_text MATCH {})",
                self.bind(Value::Text(query.clone()))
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
                    self.bind(Value::Integer(*id))
                );
                match test {
                    Test::Empty => format!("NOT EXISTS ({row})"),
                    test => format!(
                        "EXISTS ({row} AND {})",
                        self.test(&format!("item_fields.{column}"), test)
                    ),
                }
            }
            Leaf::Value { of, test } => match test {
                Test::Empty => format!("{} IS NULL", value_sql(*of)),
                // A comparison with NULL is NULL: no value passes no test.
                test => format!("coalesce({}, 0)", self.test(&value_sql(*of), test)),
            },
        }
    }

    /// `value` passes `test`. NULL when `value` is.
    fn test(&mut self, value: &str, test: &Test) -> String {
        match test {
            Test::Empty => format!("{value} IS NULL"),
            Test::Contains(needle) => format!(
                "instr(hoard_fold_value({value}), {}) > 0",
                self.bind(Value::Text(needle.clone()))
            ),
            Test::Equals(equal) => format!("{value} = {}", self.bind(equal.clone())),
            Test::Within { low, high } => {
                let mut parts = Vec::new();
                if let Some((low, included)) = low {
                    let operator = if *included { ">=" } else { ">" };
                    parts.push(format!("{value} {operator} {}", self.bind(number(*low))));
                }
                if let Some((high, included)) = high {
                    let operator = if *included { "<=" } else { "<" };
                    parts.push(format!("{value} {operator} {}", self.bind(number(*high))));
                }
                if parts.is_empty() {
                    // Validation never leaves both ends open; were it to, all values pass.
                    return format!("{value} IS NOT NULL");
                }
                format!("({})", parts.join(" AND "))
            }
        }
    }
}

/// The item's value for `of`, which is not a custom field's.
pub(crate) fn value_sql(of: Of) -> String {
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
        Of::Pages => "(SELECT count(*) FROM pages \
             WHERE pages.item_id = items.id AND pages.pending = 0)"
            .into(),
        Of::Field { .. } => unreachable!("a custom field's value is matched in its own row"),
    }
}

fn number(number: Num) -> Value {
    match number {
        Num::Int(value) => Value::Integer(value),
        Num::Real(value) => Value::Real(value),
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::params_from_iter;

    use crate::accounts::new_database;
    use crate::items::Actor;
    use crate::search::{check, conditions};

    /// The plan of the count of the query's matches, with each scope and query.
    fn plan(query: &str) -> Vec<String> {
        let db = new_database();
        db.execute_batch(
            "INSERT INTO tags (id, created_at) VALUES (1, 0);
             INSERT INTO tag_names (folded, name, tag_id, alias) VALUES ('cat', 'cat', 1, 0);
             INSERT INTO collections (id, name, folded, position, smart, created_at)
                 VALUES (1, 'box', 'box', 0, 0, 0);",
        )
        .unwrap();
        let checked = check(&db, query, 0).unwrap();
        let mut parameters = Vec::new();
        let actor = Actor {
            user: 1,
            sees_sensitive: true,
        };
        let conditions = conditions(None, checked.as_ref(), actor, &mut parameters);
        let sql = format!("EXPLAIN QUERY PLAN SELECT count(*) FROM items WHERE {conditions}");
        let mut statement = db.prepare(&sql).unwrap();
        statement
            .query_map(params_from_iter(&parameters), |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// A lone tag or collection term reads the pairs by their key and looks the items up,
    /// rather than testing every item for a pair (a scan of `items`).
    #[test]
    fn a_tag_term_and_an_in_term_read_their_pairs_by_key() {
        for (query, table) in [("cat", "item_tags"), ("in:box", "collection_items")] {
            let plan = plan(query);
            assert!(
                plan.iter()
                    .any(|line| line.starts_with(&format!("SEARCH {table} USING"))),
                "{query}: {plan:?}"
            );
            assert!(
                !plan.iter().any(|line| line.starts_with("SCAN items")),
                "{query}: {plan:?}"
            );
        }
    }
}
