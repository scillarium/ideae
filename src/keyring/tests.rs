use crate::state::APP_ID;

/// What earlier builds kept is found by the same attributes and addresses.
#[test]
fn items_are_named_as_before() {
    let db = &crate::db::password::ITEM;
    assert_eq!(db.attributes("c1"), [("application", APP_ID.to_string()), ("kind", "database-password".to_string()), ("connection", "c1".to_string())]);
    assert_eq!(db.url("c1"), format!("{APP_ID}://mysql/c1"));
    assert_eq!(db.user, "connection");
    let token = &crate::integrations::secret_store::ITEM;
    assert_eq!(token.attributes("jira@acme"), [("application", APP_ID.to_string()), ("kind", "integration-token".to_string()), ("account", "jira@acme".to_string())]);
    assert_eq!(token.url("jira@acme"), format!("{APP_ID}://token/jira@acme"));
    assert_eq!(token.user, "token");
}
