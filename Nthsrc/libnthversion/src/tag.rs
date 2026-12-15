// tag.rs
use libnthgit::errors::GitError;
use libnthgit::spawn::{spawn, SpawnOpts};

pub struct TagOpts {
    pub sign_git_tag: bool,
    pub allow_same_version: bool,
    pub tag_version_prefix: String,
    pub message: String,
}

pub async fn tag(version: &str, opts: &TagOpts, spawn_opts: &SpawnOpts) -> Result<(), GitError> {
    let tag_name = format!("{}{}", opts.tag_version_prefix, version);

    let mut flags = String::from("-");
    if opts.sign_git_tag {
        flags.push('s');
    }
    if opts.allow_same_version {
        flags.push('f');
    }
    flags.push('m');

    let message = opts.message.replace("%s", version);

    spawn(&["tag", &flags, &message, &tag_name], spawn_opts).await?;

    Ok(())
}
