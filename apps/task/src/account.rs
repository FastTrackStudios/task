//! Talking to the node and the issuer: what the node says about itself, the
//! tokens a code buys, and a refresh. Plain functions over the platform's
//! HTTP; the rules (what is asked, what an answer means) are `sign-in`'s.

use sign_in::{Attempt, Issuer, NodeInfo, TokenError, Tokens, code_body, node_info, orgs_url, refresh_body, refreshed};

use crate::platform;

/// The issuer's token endpoint.
fn token_url(issuer: &Issuer) -> String {
    format!("{}/oauth2/token", issuer.issuer.trim_end_matches('/'))
}

/// What the node at `node` says: who it takes `bearer` for, which orgs they
/// are in, where to sign in. `None` when it cannot be reached.
pub async fn discover(node: &str, bearer: Option<String>) -> Option<NodeInfo> {
    let (_, body) = platform::get_json(orgs_url(node), bearer).await?;
    Some(node_info(&body))
}

/// Buy tokens with the code the issuer sent back.
pub async fn trade_code(issuer: &Issuer, code: &str, redirect: &str, attempt: &Attempt) -> Result<Tokens, String> {
    let body = code_body(code, redirect, issuer, attempt);
    let (status, answer) = platform::post_form(token_url(issuer), body)
        .await
        .ok_or("the sign-in service could not be reached")?;
    refreshed(issuer, status, &answer, platform::unix_seconds(), None).map_err(|why| why.message)
}

/// New tokens for old ones.
pub async fn refresh(tokens: &Tokens, refresh_token: &str) -> Result<Tokens, TokenError> {
    let issuer = Issuer {
        issuer: tokens.issuer.clone(),
        client_id: tokens.client_id.clone(),
    };
    let (status, answer) = platform::post_form(token_url(&issuer), refresh_body(refresh_token, &issuer))
        .await
        .ok_or_else(|| TokenError::unavailable("the sign-in service could not be reached"))?;
    refreshed(&issuer, status, &answer, platform::unix_seconds(), Some(refresh_token))
}
