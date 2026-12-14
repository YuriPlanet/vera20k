# dmgbuild settings for the VERA20K game and launcher disk images
# (app.sh / launcher_dmg.sh):
#   dmgbuild -s dmg_settings.py -D app=<App.app> -D background=<bg.png> \
#     [-D icon=<App.icns>] [-D icon_y=212] <Volume Name> <image.dmg>
# A sibling <bg>@2x.png next to <bg>.png lets dmgbuild pack both scales into a
# HiDPI .background.tiff (660 x 388 pt). The window height adds room for
# Finder's title bar so the icon labels never clip or trigger a scrollbar, even
# when a user keeps Finder's Path Bar or Status Bar visible.
import os

app = defines["app"]  # noqa: F821 -- dmgbuild runs this file with `defines` set
background = defines["background"]  # noqa: F821
app_name = os.path.basename(app.rstrip("/"))
icon = defines.get(  # noqa: F821
    "icon", os.path.join(app, "Contents", "Resources", "VERA20K.icns")
)
icon_y = int(defines.get("icon_y", 212))  # noqa: F821

files = [app]
symlinks = {"Applications": "/Applications"}
format = "UDZO"
# hdiutil compresses at zlib level 1, its fastest, unless told otherwise.
compression_level = 9

window_rect = ((200, 200), (660, 416))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
icon_size = 128
text_size = 13
icon_locations = {app_name: (166, icon_y), "Applications": (494, icon_y)}
