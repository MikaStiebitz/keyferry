# The window of the download, for dmgbuild.
import os

here = defines["here"]  # noqa: F821
files = [defines["app"]]  # noqa: F821
symlinks = {"Applications": "/Applications"}
icon = os.path.join(here, "../../app/Resources/Keyferry.icns")
background = os.path.join(here, "background.tiff")
format = "ULFO"
window_rect = ((200, 160), (660, 420))
default_view = "icon-view"
icon_size = 112
text_size = 13
icon_locations = {"Keyferry.app": (170, 190), "Applications": (490, 190)}
# No hide_extensions: its Finder attribute on the app breaks the strict check of the signature.
