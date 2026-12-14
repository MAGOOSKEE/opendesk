# Writing an OpenDesk plugin

A plugin adds your own actions to OpenDesk: things a key does, things a dial does as you turn it, and things a slider
controls. You do not need to build or compile anything. A plugin is a folder with one file in it, `plugin.json`, and
whatever scripts that file runs.

## Try the example

1. In OpenDesk, open **Integrations**, then **Plugins**.
2. Choose **Make an example**. A plugin called *Hello* appears in the list, switched off.
3. Switch it on. OpenDesk shows everything it can run and asks you to agree.
4. On the **Keys** page, pick a key and choose **Hello** in the Action list. Save, then press the key.

## Adding someone else's plugin

Choose **Add a plugin** and pick its folder. OpenDesk copies it into your plugins folder, switched off. You can also
copy the folder there yourself (**Open the folder** shows where) and choose **Reload**.

**A plugin can do anything you can do on your computer.** Only switch on plugins you trust, and read what OpenDesk
lists before you agree. If a plugin's `plugin.json` changes, OpenDesk switches it off until you agree again. It does
not check the scripts beside it, so treat the whole folder as something you trust or don't.

## The folder

```
plugins/
  my-lamp/            the folder name is the plugin's id: a-z, 0-9, - and _
    plugin.json
    lamp.py           anything it needs
```

## plugin.json

```json
{
  "name": "My lamp",
  "description": "Shown in the list.",
  "version": "1.0",
  "settings": [
    { "id": "host", "label": "Lamp address" },
    { "id": "key", "label": "Password", "secret": true }
  ],
  "actions": [
    { "id": "toggle", "label": "Turn on or off", "short": "Lamp", "run": ["python", "lamp.py", "toggle", "{host}"] }
  ],
  "dials": [
    { "id": "bright", "label": "Brightness", "run": ["python", "lamp.py", "nudge", "{delta}"] }
  ],
  "sliders": [
    { "id": "level", "label": "Brightness", "run": ["python", "lamp.py", "set", "{value}"] }
  ]
}
```

| Field | Meaning |
|---|---|
| `name` | Required. The category in the Action list. |
| `settings` | Boxes shown on the Plugins page. `secret` ones are hidden on screen. |
| `actions` | What keys (and screen menu lines) can do. |
| `dials` | What turning an encoder can do. |
| `sliders` | What a slider can control. |

Each entry has an `id`, a `label`, and exactly one of `run` or `http`. It may also have:

- `short`: a few letters for the key's tile.
- `arg`: adds a box where the person types something for this key, dial or slider. Its text is the box's hint. Start it
  with `Optional` if the box may be left empty.

### `run`: start a program

A list: the program, then each argument. No shell is involved, so spaces and quotes in a value stay as they are. A
program named like a file in the plugin's folder is run from there; otherwise it is looked for on the computer. The
program starts in the plugin's folder.

To use different commands on different systems, give an object with `windows`, `macos`, `linux` or `default` lists.

The first line the program prints is shown as the confirmation. If it exits with anything but 0, the first line on
stderr is shown as the error. A program still running after 10 seconds is stopped.

### `http`: call a web address

```json
"http": {
  "method": "POST",
  "url": "http://{host}/api/lamp/{arg}",
  "headers": { "Authorization": "Bearer {key}" },
  "body": { "on": true }
}
```

`method` is GET (the default), POST, PUT, PATCH or DELETE. Any answer from 200 to 299 counts as success. Redirects are
not followed, and a request gives up after 10 seconds.

## Placeholders

| Placeholder | Becomes |
|---|---|
| `{arg}` | What was typed in the box for this key, dial or slider. |
| `{value}` | A slider's position, 0 to 100, after calibration. |
| `{delta}` | How far a dial moved, in percent: clicks times the step chosen for that dial. Negative is anticlockwise. |
| `{your-setting}` | The setting with that `id`. |

Other braces are left alone, so JSON bodies can be written as they are. In a URL, `{arg}`, `{value}` and `{delta}` are
percent-encoded; settings are not, so a setting can hold a whole address. In a JSON body, values are escaped to sit
inside a string: write `"name": "{arg}"`, but `"level": {value}`.

## Fast movement

A dial or slider can move many times a second. While one run is going OpenDesk gathers the later moves into one: a
slider sends its newest position, a dial adds its clicks together.

## Backups

An OpenDesk export keeps which keys use a plugin, but not the plugin, its settings or your agreement to it. On another
computer, add the plugin again, switch it on and fill in its settings.

## When something does not work

- A plugin that cannot be read is listed with the reason.
- Errors from a run appear as a message at the bottom of the OpenDesk window.
- After editing `plugin.json`, choose **Reload** and switch the plugin on again.

Two examples are in [examples/plugins](examples/plugins): `hello` runs a program, `webhook` calls a web address.
