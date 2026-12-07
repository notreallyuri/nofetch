# nofetch

A small system fetch: modules configured in Lua, drawn beside an ASCII or image
logo. Made to work with my [nothings dotfiles](https://github.com/notreallyuri/dotfiles).

## Install

```sh
nix run github:notreallyuri/nofetch     # or add the flake as an input
cargo install --path .                  # needs a C compiler for the vendored Lua
```

With Nix, `nix develop` gives you a shell with everything needed to build.

## Usage

```sh
nofetch                  # ~/.config/nothings/nofetch.lua, logo guessed from the OS
nofetch -c minimal       # ~/.config/nothings/minimal.lua
nofetch -a kitty         # a logo from ~/.config/nothings/arts/
nofetch -a arch -C blue  # ASCII logo in one color, by name or hex (-C 7aa2f7)
nofetch -A               # draw a GIF as a still
```

`nofetch --help` covers the file layout and which terminals animate GIFs.

## Logos

ASCII logos go in `~/.config/nothings/arts/` and use fastfetch's color markers,
so [its logo files](https://github.com/fastfetch-cli/fastfetch/tree/dev/src/logo/ascii)
work as they are, bar the few that use `$$` without a marker:

```
$1▜███▙       $2▜███▙  ▟███▛
 $1▜███▙       $2▜███▙▟███▛
```

`$1` to `$9` switch to that color of the palette until the next marker. The palette
is `art.colors` if you set it, else the logo's own for a fastfetch logo, else one
that suits your OS. One shorter than the logo asks for repeats.
`$$` is a literal dollar, but only in a logo that has markers: start one that has
none with `$1`. A logo without markers is drawn in the first color, and `--color`
paints either kind in the color you name.

When the logo and the info don't fit side by side, nofetch tries `<name>_small`, then
puts the info below the logo, then leaves the logo out.

## Configuration

The first run writes a commented
[default config](default_nofetch.lua). On Windows it lives in
`%APPDATA%\nothings`.

```lua
return {
	art = { name = "arch", colors = { "cyan", "blue" } }, -- both optional
	modules = {
		{ type = "title", format = "{1} @ {2}" },
		{ type = "custom", fill = "─", value = "╭{}╮" },
		{ type = "cpu", format = "{label:red} {1}" },
		{ type = "disk", label = "Games", path = "/mnt/games", thresholds = { 70, 90 },
		  format = "{1} / {2} ({3:dynamic})" },
		{ type = "colors", symbol = "circle" },
	},
}
```

| `type` | Values for `format` |
| --- | --- |
| `title` | `{1}` user, `{2}` host |
| `os` | `{1}` name, `{2}` kernel |
| `memory`, `swap`, `disk` | `{1}` used, `{2}` total, `{3}` percent |
| `battery` | `{1}` charge, `{2}` status, one line per battery |
| `terminal` | `{1}` name, `{2}` version if it gives one |
| `kernel` `uptime` `os_age` `packages` `shell` `wm` `cpu` `gpu` `gpu_driver` `local_ip` | `{1}` |
| `display` | `{1}`, one line per monitor |
| `custom` | whatever `value` gives, see below. Without a `label`, `icon` or `format` it is literal text, or with `fill`, a separator whose `{}` is filled (`width = "full"`, `"fit"` or `"label"`) |
| `colors` | no `format`: `symbol` is `circle`, `square`, `small_square` or any string |

In a `format`, `{label}` is the module's label, `{1:blue}` colors a value, and
`{3:dynamic}` goes green, yellow or red by `thresholds` (default `{ 60, 80 }`). Put the
higher one first for something that runs out, as `battery` does with `{ 50, 20 }`.

A row is hidden when there is nothing behind it: no swap, no battery, no network, or a
`disk` whose `path` is missing or is an empty mount point.


### Aligning labels

`{label:pad}` pads a label to the widest one that asks for it, and a separator with
`width = "label"` fills to the same width, so a box around the labels sizes itself.
`{1:8}` pads anything to a fixed width. Both combine with a color. The config is
ordinary Lua, so repeated rows can be a function:

```lua
local function row(type, label, color)
	return { type = type, label = label, format = "│ {label:" .. color .. ":pad} │ {1}" }
end

return {
	modules = {
		{ type = "custom", fill = "─", width = "label", value = "   ┌─{}─┐" },
		row("os", "OS", "blue"),
		row("kernel", "Kernel", "red"),
		{ type = "custom", fill = "─", width = "label", value = "   └─{}─┘" },
	},
}
```

### Your own rows

Give a `custom` module a `label`, `icon` or `format` and it is a row like any other.
Its `value` is text or a function, and a function can return several values:

```lua
local cringe = require("cringe") -- cringe.lua, beside the config

{ type = "custom", label = "Song", value = sh("playerctl metadata title") },
{ type = "custom", label = "Load", format = "{1} ({2})", value = function()
	local f = assert(io.open("/proc/loadavg"))
	local one, five = f:read("n", "n")
	f:close()
	return one, five
end },
{ type = "custom", value = cringe.random_text },
```

`format` can be a function too, on any module. It gets the values as `v[1]`, `v[2]`,
… and the label as `v.label`, and returns a format, so `{label:pad}` still works:

```lua
{ type = "gpu", format = function(v)
	return "│ {label:red:pad} │ " .. v[1]:gsub("AMD ", "")
end },
```

Returning `nil` from either hides the row. So does a row whose `value` is missing. An
error hides it with a warning, and everything else still draws.

`sh(command, { timeout = 500 })` runs a shell command and returns its output. If it
fails, prints nothing or takes longer than `timeout` milliseconds, it returns `nil`
and the reason. Commands run one after another, so each adds to the time nofetch takes.

### Colors

black, red, green, yellow, blue, magenta, cyan, white, gray, a `bright_` version of
each of the first eight, or hex as `#7aa2f7` or `#abc`. They work in `color`,
`art.colors` and formats (`{label:#7aa2f7:pad}`). Hex becomes the nearest basic color
on terminals without truecolor. Anything else is ignored with a warning.

On Nix, packages are counted from each profile's closure. That is slow the first
time after a rebuild, then cached in `~/.cache/nofetch`.
