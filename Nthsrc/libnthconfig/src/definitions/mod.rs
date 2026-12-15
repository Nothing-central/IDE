pub mod definition;
pub mod definitions;
pub mod index;
mod table;

pub use definition::{Def, Definition, Flatten};
pub use definitions::{definitions, Definitions};
pub use index::{flatten, DefinitionSet};
