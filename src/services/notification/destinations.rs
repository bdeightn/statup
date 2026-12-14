//! What a destination may be: its name and the address it posts to.

use crate::models::ChannelKind;
use crate::services::AuthService;

/// Long enough for a channel and its team, short enough for one line of the
/// list.
const MAX_NAME_CHARS: usize = 60;
const MAX_TARGET_CHARS: usize = 2000;
/// A few people, or one mailing list: a longer list belongs to the mail
/// server.
const MAX_ADDRESSES: usize = 50;

/// Why a name is refused, as a message key.
pub fn destination_name_refusal(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Some("notifications.name_required");
    }
    (name.chars().count() > MAX_NAME_CHARS).then_some("notifications.name_too_long")
}

/// The address as saved: a bare ntfy topic, as its app names it, lives on
/// the server the field starts with.
pub fn completed_target(kind: ChannelKind, target: &str) -> String {
    match kind.prefill() {
        Some(server) if is_topic(target) => format!("{server}{target}"),
        _ => target.to_string(),
    }
}

/// A topic name as ntfy accepts one.
fn is_topic(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The one gate for what a destination may reach, as a message key when
/// refused. A hosted instance will add its own limits here, such as private
/// addresses, and the sending stays as it is.
pub fn destination_allowed(kind: ChannelKind, target: &str) -> Result<(), &'static str> {
    if kind == ChannelKind::Email {
        return email_addresses(target).map(drop);
    }
    if kind == ChannelKind::Xmpp {
        return parse_xmpp_recipients(target).map(drop);
    }
    if target.is_empty() {
        return Err("notifications.target_required");
    }
    let Ok(url) = reqwest::Url::parse(target) else {
        return Err("notifications.target_invalid");
    };
    if target.chars().count() > MAX_TARGET_CHARS
        || !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
    {
        return Err("notifications.target_invalid");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("notifications.target_credentials");
    }
    if kind.needs_https() && url.scheme() != "https" {
        return Err("notifications.target_https");
    }
    if kind == ChannelKind::Ntfy && !has_topic(&url) {
        return Err("notifications.target_topic");
    }
    Ok(())
}

/// The addresses of an email destination, checked and as stored: in lower
/// case, separated by commas.
pub fn email_addresses(target: &str) -> Result<String, &'static str> {
    let addresses = target
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|address| !address.is_empty())
        .map(|address| {
            AuthService::normalize_email(address).map_err(|_| "notifications.address_invalid")
        })
        .collect::<Result<Vec<_>, _>>()?;
    if addresses.is_empty() {
        return Err("notifications.addresses_required");
    }
    if addresses.len() > MAX_ADDRESSES {
        return Err("notifications.addresses_too_many");
    }
    Ok(addresses.join(", "))
}

/// An ntfy address ends with the topic: `https://ntfy.sh/statup-acme`.
fn has_topic(url: &reqwest::Url) -> bool {
    url.path_segments()
        .is_some_and(|mut segments| segments.any(|segment| !segment.is_empty()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum XmppRecipientKind {
    Direct,
    Muc,
}

/// Parses an HTTPS XMPP bridge URL ending in a bare JID (`local@domain`),
/// e.g.:
/// - `https://xmpp.example.com/muc/alerts@conference.example.com` -> Muc
/// - `https://xmpp.example.com/chat/karl@example.com` -> Direct
/// - `https://xmpp.example.com/send/karl@example.com?muc=true` -> Muc
pub(crate) fn parse_xmpp_target(url: &reqwest::Url) -> Option<(XmppRecipientKind, String)> {
    let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let raw_jid = *segments.last()?;
    let jid = percent_encoding::percent_decode_str(raw_jid)
        .decode_utf8()
        .ok()?
        .into_owned();

    let (local, domain) = jid.split_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || local.chars().any(char::is_whitespace)
        || domain.chars().any(char::is_whitespace)
    {
        return None;
    }

    // Detect MUC vs direct user from path segment (`/muc/...`) or query (`?type=groupchat` / `?muc=1`)
    let prev_segment = segments
        .len()
        .checked_sub(2)
        .and_then(|i| segments.get(i))
        .copied();
    let query_is_muc = url.query_pairs().any(|(k, v)| {
        (k == "muc" && matches!(v.as_ref(), "1" | "true")) || (k == "type" && v == "groupchat")
    });

    let kind = if prev_segment == Some("muc") || prev_segment == Some("room") || query_is_muc {
        XmppRecipientKind::Muc
    } else {
        XmppRecipientKind::Direct
    };

    Some((kind, jid))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmppRecipient {
    pub jid: String,
    pub muc: bool,
}

impl XmppRecipient {
    fn parse(raw: &str) -> Result<Self, &'static str> {
        let raw = raw.trim();
        let (candidate, muc) = if let Some(rest) = raw.strip_prefix("muc:") {
            (rest, true)
        } else if let Some(rest) = raw.strip_prefix("xmpp:") {
            match rest.strip_suffix("?join") {
                Some(room) => (room, true),
                None => (rest, false),
            }
        } else {
            (raw, false)
        };

        let jid = candidate.to_lowercase();
        let Some((node, domain)) = jid.split_once('@') else {
            return Err("notifications.jid_invalid");
        };
        if node.is_empty()
            || domain.is_empty()
            || !domain.contains('.')
            || domain.starts_with('.')
            || domain.ends_with('.')
            || domain.contains('@')
            || domain.contains('/')
            || jid.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("notifications.jid_invalid");
        }
        Ok(Self { jid, muc })
    }

    fn as_stored(&self) -> String {
        if self.muc {
            format!("muc:{}", self.jid)
        } else {
            self.jid.clone()
        }
    }
}

/// Parses and validates a comma-, semicolon-, or whitespace-separated list of
/// XMPP JIDs (`user@example.com` or `muc:room@conference.example.com`).
pub fn parse_xmpp_recipients(target: &str) -> Result<Vec<XmppRecipient>, &'static str> {
    let recipients = target
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(XmppRecipient::parse)
        .collect::<Result<Vec<_>, _>>()?;
    if recipients.is_empty() {
        return Err("notifications.jids_required");
    }
    if recipients.len() > MAX_ADDRESSES {
        return Err("notifications.addresses_too_many");
    }
    Ok(recipients)
}

/// Validates and normalizes XMPP targets for database storage:
/// `" OPS@example.com; xmpp:Alerts@conference.example.com?join "`
/// -> `"ops@example.com, muc:alerts@conference.example.com"`
pub fn xmpp_targets(target: &str) -> Result<String, &'static str> {
    let recipients = parse_xmpp_recipients(target)?;
    Ok(recipients
        .iter()
        .map(XmppRecipient::as_stored)
        .collect::<Vec<_>>()
        .join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_needed_and_kept_short() {
        assert_eq!(
            destination_name_refusal("  "),
            Some("notifications.name_required")
        );
        assert_eq!(
            destination_name_refusal(&"é".repeat(61)),
            Some("notifications.name_too_long")
        );
        assert_eq!(destination_name_refusal("Canal #informatique"), None);
    }

    #[test]
    fn a_hosted_tool_takes_https_only() {
        let teams = "https://prod-00.westeurope.logic.azure.com/workflows/abc";
        assert_eq!(destination_allowed(ChannelKind::Teams, teams), Ok(()));
        assert_eq!(
            destination_allowed(ChannelKind::Slack, "http://hooks.slack.com/services/x"),
            Err("notifications.target_https")
        );
        assert_eq!(
            destination_allowed(ChannelKind::Mattermost, "http://chat.local/hooks/x"),
            Ok(())
        );
        assert_eq!(
            destination_allowed(ChannelKind::Webhook, "http://n8n.local:5678/webhook/x"),
            Ok(())
        );
    }

    #[test]
    fn an_address_must_be_a_web_address_without_credentials() {
        let refused = |target: &str| destination_allowed(ChannelKind::Webhook, target);
        assert_eq!(refused(""), Err("notifications.target_required"));
        assert_eq!(
            refused("hooks.slack.com"),
            Err("notifications.target_invalid")
        );
        assert_eq!(
            refused("ftp://files.local/x"),
            Err("notifications.target_invalid")
        );
        assert_eq!(
            refused(&format!("https://example.com/{}", "a".repeat(2000))),
            Err("notifications.target_invalid")
        );
        assert_eq!(
            refused("https://user:secret@example.com/hook"),
            Err("notifications.target_credentials")
        );
    }

    #[test]
    fn a_bare_ntfy_topic_is_on_the_public_server() {
        assert_eq!(
            completed_target(ChannelKind::Ntfy, "statup-alerts_1"),
            "https://ntfy.sh/statup-alerts_1"
        );
        let own = "https://ntfy.example.com/alerts";
        assert_eq!(completed_target(ChannelKind::Ntfy, own), own);
        assert_eq!(completed_target(ChannelKind::Ntfy, "my topic"), "my topic");
        assert_eq!(
            completed_target(ChannelKind::Ntfy, &"a".repeat(65)),
            "a".repeat(65)
        );
        assert_eq!(completed_target(ChannelKind::Webhook, "alerts"), "alerts");
    }

    #[test]
    fn an_ntfy_address_names_its_topic() {
        assert_eq!(
            destination_allowed(ChannelKind::Ntfy, "https://ntfy.sh/"),
            Err("notifications.target_topic")
        );
        assert_eq!(
            destination_allowed(ChannelKind::Ntfy, "https://ntfy.sh/statup-acme"),
            Ok(())
        );
    }

    #[test]
    fn email_addresses_are_checked_and_kept_in_lower_case() {
        assert_eq!(
            email_addresses(" IT@example.com;board@example.com\nops@example.com "),
            Ok("it@example.com, board@example.com, ops@example.com".to_string())
        );
        assert_eq!(
            destination_allowed(ChannelKind::Email, "it@example.com, nobody"),
            Err("notifications.address_invalid")
        );
        assert_eq!(
            destination_allowed(ChannelKind::Email, " , "),
            Err("notifications.addresses_required")
        );
        let many: Vec<String> = (0..51).map(|n| format!("p{n}@example.com")).collect();
        assert_eq!(
            destination_allowed(ChannelKind::Email, &many.join(",")),
            Err("notifications.addresses_too_many")
        );
    }
}
