pub(crate) fn conversation(agent: &str, content: &str) -> String {
    format!("{agent}:\n{content}")
}
pub(crate) fn command(text: &str) -> &str {
    text.split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
}
pub(crate) struct Context {
    pub user: i64,
    pub admin: bool,
    pub trusted: bool,
    pub initialized: bool,
    pub group: bool,
    pub topic: Option<i64>,
}
pub(crate) fn reply(command: &str, context: Context) -> String {
    let Context {
        user,
        admin,
        trusted,
        initialized,
        group,
        topic,
    } = context;
    match command {
        "/whoami" => format!(
            "user_id: {user}\nIdentity: {}{}",
            if admin {
                "administrator"
            } else if trusted {
                "trusted"
            } else {
                "untrusted"
            },
            if initialized {
                ""
            } else {
                "\nAdd your user_id to the administrator configuration and restart the Gateway."
            }
        ),
        "/help" => "/help\n/whoami\n/manage".into(),
        "/manage" if trusted && initialized => format!(
            "Current location: {}\nAction scope: {}",
            if group {
                if topic.is_some() { "Topic" } else { "Group" }
            } else {
                "private chat"
            },
            if group {
                if topic.is_some() {
                    "current Topic"
                } else {
                    "current Group"
                }
            } else if admin {
                "global"
            } else {
                "personal"
            }
        ),
        _ => "Use /whoami to obtain your identity and complete administrator setup.".into(),
    }
}
