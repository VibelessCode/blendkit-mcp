"""Let the normal add-on startup handle OAuth renewal in its own Blender window."""
import time
import importlib
import bpy

addon = next((a for a in bpy.context.preferences.addons
              if a.module.split('.')[-1] in ('blenderkit', 'blendkit')), None)
started = time.monotonic()


def finish():
    elapsed = time.monotonic() - started
    if addon and elapsed < 23:
        bk = importlib.import_module(addon.module)
        if elapsed < 4 or bk.global_vars.BKIT_PROFILE is None:
            return 0.5
    bpy.ops.wm.quit_blender()
    return None


bpy.app.timers.register(finish, first_interval=1)
