"""Run with factory preferences and disabled auto-execution. Save a unique project copy."""
import json
from pathlib import Path
import sys
import bpy

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
from place import place

request = json.loads(Path(sys.argv[-1]).read_text(encoding="utf-8"))
try:
    if request["source"]:
        bpy.ops.wm.open_mainfile(filepath=request["source"], load_ui=False, use_scripts=False)
        if not bpy.data.filepath:
            raise ValueError("Could not open source .blend file")
    else:
        bpy.ops.wm.read_factory_settings(use_empty=True)
    objects = place(request["items"], live=False)
    path = Path(request["output"])
    if path.exists():
        raise ValueError("The destination already exists")
    if not request["source"]:
        bpy.ops.file.pack_all()
    result = bpy.ops.wm.save_as_mainfile(filepath=str(path), relative_remap=True, compress=True)
    if "FINISHED" not in result or not path.is_file():
        raise ValueError("Blender could not save the project copy")
    reply = {"path": str(path), "imports": objects, "bytes": path.stat().st_size}
except (ValueError, RuntimeError, OSError) as e:
    reply = {"error": str(e)[:1000]}
print("BLENDKIT_RESULT=" + json.dumps(reply, ensure_ascii=True), flush=True)
