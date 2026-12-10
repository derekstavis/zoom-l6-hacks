# Mixer installation guide data

The generated `l6patch catalog --format json` includes model support links and
installation steps from `models.json`. The website supplies the shared SD card
preparation step and keeps the ordering from this file. A step's `detail` is
plain text with optional `**bold**` spans for buttons or menu names.

Update this file for model-specific instruction changes. Patch titles, patch
categories, visibility, and peer relationships belong in each patch's
`package.toml` instead.
