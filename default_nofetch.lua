-- nofetch default configuration
-- Auto-generated on first launch.

return {
	art = {
		-- Leave empty to auto-detect your OS logo, or specify a name like "arch", "windows", etc.
		-- name = "arch",
		-- Override default logo colors (optional). $1 in an ASCII logo is the first
		-- color, $2 the second, and so on; a logo without markers only uses the first.
		-- colors = { "cyan", "blue" },
	},
	modules = {
		-- The title module shows user@hostname
		{ type = "title", icon = "", format = "{1} @ {2}" },

		-- A box around the labels. `pad` below pads each label to the widest one, and
		-- width = "label" makes the borders match, so it all resizes by itself.
		{ type = "custom", fill = "─", width = "label", value = "   ┌─{}─┐" },

		-- System Information
		{ type = "os", label = "OS", separator = "", format = "│ {label:blue:pad} │ {1}" },
		{ type = "kernel", label = "Kernel", separator = "", format = "│ {label:cyan:pad} │ {1}" },
		{ type = "uptime", label = "Uptime", separator = "", format = "│ {label:cyan:pad} │ {1}" },
		{ type = "packages", label = "Packs", separator = "", format = "│ {label:cyan:pad} │ {1}" },
		{ type = "shell", label = "Shell", separator = "", format = "│ {label:cyan:pad} │ {1}" },
		{ type = "terminal", label = "Term", separator = "", format = "│ {label:cyan:pad} │ {1}" },
		{ type = "wm", label = "WM", separator = "", format = "│ {label:cyan:pad} │ {1}" },

		-- Hardware Information
		{ type = "display", label = "Disp", separator = "", format = "│ {label:green:pad} │ {1}" },
		{ type = "cpu", label = "CPU", separator = "", format = "│ {label:red:pad} │ {1}" },
		{ type = "gpu", label = "GPU", separator = "", format = "│ {label:red:pad} │ {1}" },
		{ type = "gpu_driver", label = "Driver", separator = "", format = "│ {label:red:pad} │ {1}" },

		-- Usage Information (with dynamic colors based on thresholds)
		{
			type = "memory",
			label = "Mem",
			separator = "",
			format = "│ {label:magenta:pad} │ {1} / {2} ({3:dynamic})",
			thresholds = { 60, 80 }, -- Turns yellow at 60%, red at 80%
		},

		-- Hidden on machines without swap or a battery.
		{ type = "swap", label = "Swap", separator = "", format = "│ {label:magenta:pad} │ {1} / {2} ({3:dynamic})" },
		{ type = "battery", label = "Bat", separator = "", format = "│ {label:magenta:pad} │ {1:dynamic} ({2})" },

		-- Disk usage. You can add multiple disks by specifying the `path`.
		{
			type = "disk",
			label = "Disk",
			separator = "",
			format = "│ {label:magenta:pad} │ {1} / {2} ({3:dynamic})",
			thresholds = { 70, 90 },
			-- For Windows, use a path like "C:\\" or "Z:\\"
			path = "/", -- Default Linux root
		},

		-- Example of adding a second disk (e.g., Home folder or Games drive)
		-- {
		--     type = "disk",
		--     label = "Home",
		--     separator = "",
		--     format = "│ {label:magenta:pad} │ {1} / {2} ({3:dynamic})",
		--     thresholds = { 70, 90 },
		--     path = "/home",
		-- },

		{ type = "os_age", label = "Age", separator = "", format = "│ {label:gray:pad} │ {1}" },

		-- Your own row, from a command. It is hidden if the command prints nothing.
		-- { type = "custom", label = "Song", format = "│ {label:yellow:pad} │ {1}",
		--   value = sh("playerctl metadata title") },

		-- Bottom border
		{ type = "custom", fill = "─", width = "label", value = "   └─{}─┘" },

		-- Blank line spacer
		{ type = "custom", value = "" },

		-- Color palette showcase at the bottom
		{ type = "colors", symbol = "circle" },
	},
}
