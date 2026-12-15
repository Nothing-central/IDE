# IDE components

Each component has a `manifest.json`. Bundled files are installed under that
component's directory; user managed installs should live in the same logical
layout below the IDE data directory. A component manager can use `requires` to
warn which features will stop working before removal. `core` is required and
cannot be removed. Node may be resolved from a user selected installation.

The small and full offline installer compositions are recorded in
`../installers/`. Tool installation, updates, dependency warnings, and choosing
a custom Node path are implemented with the component manager UI in milestone 5.
