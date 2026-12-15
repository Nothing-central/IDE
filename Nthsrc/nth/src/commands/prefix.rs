//! Port of `lib/commands/prefix.js`.

use crate::base_cmd::BaseCommand;
use crate::npm::Npm;
use libnthproclog::output;

pub const COMMAND: BaseCommand = BaseCommand {
    name: "prefix",
    description: "Display prefix",
    usage: &[""],
    params: &["global"],
    skip_config_validation: false,
};

pub fn exec(npm: &mut Npm) -> Result<(), crate::npm::NpmError> {
    output::standard(npm.prefix().to_string_lossy().into_owned());
    Ok(())
}
