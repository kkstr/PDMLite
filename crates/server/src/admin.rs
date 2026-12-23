//! The requests under `/admin`. The rules are all in the `vault` library.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use vault::{
    AdminEntry, Group, GroupInput, NewUser, SignIn, Transition, User, UserInput, Variable,
    VariableInput, Vault, Workflow, WorkflowInput,
};

use crate::{Caller, Done, Failure, Key, Reply, Root, from_json, with_vault};

/// An ID in a path. Anything that isn't a number names nothing.
fn id(text: &str) -> Result<i64, Failure> {
    text.parse().map_err(|_| {
        Failure(
            StatusCode::NOT_FOUND,
            "there is nothing by that number".into(),
        )
    })
}

/// Runs a piece of work that answers with JSON.
async fn answer<T: Send + 'static>(
    root: Root,
    work: impl FnOnce(&Vault) -> vault::Result<T> + Send + 'static,
) -> Reply<T> {
    with_vault(root, move |vault| Ok(Json(work(vault)?))).await
}

pub(crate) async fn users(State(root): State<Root>) -> Reply<Vec<User>> {
    answer(root, |vault| vault.accounts()).await
}

pub(crate) async fn add_user(
    Caller(actor): Caller,
    State(root): State<Root>,
    body: Bytes,
) -> Reply<User> {
    let user: NewUser = from_json(&body)?;
    answer(root, move |vault| vault.add_user(&actor, &user)).await
}

pub(crate) async fn change_user(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(user): Path<String>,
    body: Bytes,
) -> Reply<User> {
    let (user, change) = (id(&user)?, from_json::<UserInput>(&body)?);
    answer(root, move |vault| vault.change_user(&actor, user, &change)).await
}

#[derive(Deserialize)]
struct Password {
    password: String,
}

pub(crate) async fn set_password(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(user): Path<String>,
    body: Bytes,
) -> Reply<Done> {
    let (user, new) = (id(&user)?, from_json::<Password>(&body)?);
    answer(root, move |vault| {
        vault.reset_password(&actor, user, &new.password)?;
        Ok(Done {})
    })
    .await
}

pub(crate) async fn computers(
    State(root): State<Root>,
    Path(user): Path<String>,
) -> Reply<Vec<SignIn>> {
    let user = id(&user)?;
    answer(root, move |vault| vault.sign_ins(user)).await
}

#[derive(Deserialize)]
struct Computer {
    computer: String,
}

pub(crate) async fn sign_out(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(user): Path<String>,
    body: Bytes,
) -> Reply<Done> {
    let (user, on) = (id(&user)?, from_json::<Computer>(&body)?);
    answer(root, move |vault| {
        vault.sign_out_user(&actor, user, &on.computer)?;
        Ok(Done {})
    })
    .await
}

pub(crate) async fn groups(State(root): State<Root>) -> Reply<Vec<Group>> {
    answer(root, |vault| vault.groups()).await
}

pub(crate) async fn add_group(
    Caller(actor): Caller,
    State(root): State<Root>,
    body: Bytes,
) -> Reply<Group> {
    let group: GroupInput = from_json(&body)?;
    answer(root, move |vault| vault.add_group(&actor, &group)).await
}

pub(crate) async fn change_group(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(group): Path<String>,
    body: Bytes,
) -> Reply<Group> {
    let (group, change) = (id(&group)?, from_json::<GroupInput>(&body)?);
    answer(root, move |vault| {
        vault.change_group(&actor, group, &change)
    })
    .await
}

pub(crate) async fn delete_group(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(group): Path<String>,
) -> Reply<Done> {
    let group = id(&group)?;
    answer(root, move |vault| {
        vault.delete_group(&actor, group)?;
        Ok(Done {})
    })
    .await
}

pub(crate) async fn variables(State(root): State<Root>) -> Reply<Vec<Variable>> {
    answer(root, |vault| vault.variables()).await
}

pub(crate) async fn add_variable(
    Caller(actor): Caller,
    State(root): State<Root>,
    body: Bytes,
) -> Reply<Variable> {
    let variable: VariableInput = from_json(&body)?;
    answer(root, move |vault| vault.add_variable(&actor, &variable)).await
}

pub(crate) async fn change_variable(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(variable): Path<String>,
    body: Bytes,
) -> Reply<Variable> {
    let (variable, change) = (id(&variable)?, from_json::<VariableInput>(&body)?);
    answer(root, move |vault| {
        vault.change_variable(&actor, variable, &change)
    })
    .await
}

#[derive(Deserialize)]
struct Order {
    ids: Vec<i64>,
}

pub(crate) async fn order_variables(
    Caller(actor): Caller,
    State(root): State<Root>,
    body: Bytes,
) -> Reply<Vec<Variable>> {
    let order: Order = from_json(&body)?;
    answer(root, move |vault| vault.order_variables(&actor, &order.ids)).await
}

pub(crate) async fn workflow(State(root): State<Root>) -> Reply<Workflow> {
    answer(root, |vault| vault.workflow()).await
}

pub(crate) async fn transitions(
    Key(key): Key,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Vec<Transition>> {
    answer(root, move |vault| vault.transitions_for(&key, &name)).await
}

pub(crate) async fn set_workflow(
    Caller(actor): Caller,
    State(root): State<Root>,
    body: Bytes,
) -> Reply<Workflow> {
    // Said in full, because an unknown field here means a newer program, and it holds no secret.
    let workflow: WorkflowInput = serde_json::from_slice(&body).map_err(|e| {
        let message = format!("the workflow is not right: {e}");
        Failure(StatusCode::BAD_REQUEST, message)
    })?;
    answer(root, move |vault| vault.set_workflow(&actor, &workflow)).await
}

#[derive(Deserialize)]
pub(crate) struct Page {
    before: Option<i64>,
    limit: Option<u32>,
}

/// The admin log, newest first, a page at a time.
pub(crate) async fn log(
    Query(page): Query<Page>,
    State(root): State<Root>,
) -> Reply<Vec<AdminEntry>> {
    let limit = page.limit.unwrap_or(100).min(1000);
    answer(root, move |vault| vault.admin_log(page.before, limit)).await
}
