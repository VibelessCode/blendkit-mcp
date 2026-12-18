"""Common Blender code for isolated file builds and guarded live scene edits."""
import bpy
import math
from mathutils import Vector


def choose(names, name):
    if name:
        exact = [n for n in names if n.strip().casefold() == name.strip().casefold()]
        if len(exact) == 1:
            return exact[0]
        raise ValueError("No unique match for " + name + ". Available: " + repr(names[:25]))
    if len(names) != 1:
        raise ValueError("Set datablock to one of " + repr(names[:25]))
    return names[0]


def append_block(item, group):
    with bpy.data.libraries.load(item["path"], link=False, relative=False) as (source, dest):
        names = list(getattr(source, group))
        name = item.get("datablock")
        if not name:
            hint = item.get("library_name") or ""
            name = next((n for n in names if hint.strip().casefold() == n.strip().casefold()), None)
        if not name and len(names) > 1:
            # Prefer the author-marked root asset over helper groups/collections.
            with bpy.data.libraries.load(item["path"], link=False, assets_only=True) as (marked, unused):
                marked_names = list(getattr(marked, group))
            if len(marked_names) == 1:
                name = marked_names[0]
        if not names and group == "collections":
            dest.objects = list(source.objects)
            group = "objects"
        else:
            setattr(dest, group, [choose(names, name)])
    blocks = list(getattr(dest, group))
    if not blocks or any(b is None for b in blocks):
        raise ValueError("Blender could not load the requested " + group)
    if group == "objects":
        collection = bpy.data.collections.new(item.get("library_name") or "Blendkit model")
        for obj in blocks:
            collection.objects.link(obj)
        return collection
    return blocks[0]


def environment(item, scene):
    image = bpy.data.images.load(item["path"], check_existing=True)
    if not image.size[0]:
        raise ValueError("Cannot read the HDR environment")
    world = bpy.data.worlds.new(item.get("library_name") or image.name)
    if bpy.app.version < (5, 0, 0):
        world.use_nodes = True
    nodes = world.node_tree.nodes
    links = world.node_tree.links
    nodes.clear()
    def node(kind, x):
        result = nodes.new(kind)
        result.location = (x, 0)
        return result
    texcoord = node("ShaderNodeTexCoord", -990)
    mapping = node("ShaderNodeMapping", -750)
    mapping.inputs["Rotation"].default_value[2] = math.radians(item["rotation_z"])
    env = node("ShaderNodeTexEnvironment", -475)
    env.image = image
    light = node("ShaderNodeBackground", -120)
    light.inputs["Strength"].default_value = item["strength"]
    output = node("ShaderNodeOutputWorld", 120)
    links.new(texcoord.outputs["Generated"], mapping.inputs["Vector"])
    links.new(mapping.outputs["Vector"], env.inputs["Vector"])
    links.new(env.outputs["Color"], light.inputs["Color"])
    links.new(light.outputs[0], output.inputs["Surface"])
    if scene.world and scene.world.users == 1:
        scene.world.use_fake_user = True
    scene.world = world
    return world


def place(items, live):
    scene = bpy.context.scene
    results = []
    for item in items:
        kind = item["kind"]
        target = item.get("target")
        if target and kind not in ("material", "nodegroup"):
            raise ValueError("Only materials and geometry node groups support target")
        if target:
            obj = scene.objects.get(target)
            if obj is None:
                obj = scene.objects[choose([o.name for o in scene.objects], target)]
            if obj.type != "MESH":
                raise ValueError("target must name a mesh object")
        result = {"type": kind}
        if kind == "hdr":
            block = environment(item, scene)
        elif kind in ("model", "printable"):
            block = append_block(item, "collections")
            scene.collection.children.link(block)
            root = bpy.data.objects.new(block.name + " · Placement", None)
            root.empty_display_type = "PLAIN_AXES"
            root.empty_display_size = 0.1
            members = list(block.all_objects)
            for ob in members:
                if ob.parent is None:
                    ob.parent = root
            block.objects.link(root)
            root.location = Vector(item["location"])
            root.rotation_euler.z = math.radians(item["rotation_z"])
            root.scale = (item["scale"],) * 3
            result.update(root=root.name, object_count=len(members),
                          meshes=[o.name for o in members if o.type == "MESH"][:60])
        elif kind == "scene":
            block = append_block(item, "scenes")
            if not live:
                scene = block
                bpy.context.window.scene = scene
        elif kind == "material":
            block = append_block(item, "materials")
            block.use_fake_user = True
            if item["displacement"] == "bump":
                block.displacement_method = "BUMP"
            result["displacement"] = block.displacement_method
            if target:
                i = item["slot"]
                if i > len(obj.material_slots):
                    raise ValueError("The requested slot is beyond the next available slot")
                if i == len(obj.material_slots):
                    if obj.data.users > 1:
                        obj.data = obj.data.copy()
                    obj.data.materials.append(block)
                else:
                    slot = obj.material_slots[i]
                    if obj.data.users > 1:
                        slot.link = "OBJECT"
                    slot.material = block
                result.update(target=obj.name, slot=i)
                if not obj.data.uv_layers:
                    result["mapping_note"] = "Mesh has no UV map. Check the material's texture coordinates."
        elif kind in ("brush", "nodegroup"):
            block = append_block(item, "brushes" if kind == "brush" else "node_groups")
            block.use_fake_user = True
            if target:
                if block.bl_idname != "GeometryNodeTree":
                    raise ValueError("Only geometry node groups support a target mesh")
                modifier = obj.modifiers.new(block.name, "NODES")
                modifier.node_group = block
                result.update(target=obj.name, modifier=modifier.name)
        else:
            raise ValueError("This format is download only")
        for key in ("asset_base_id", "version_id", "creator", "license", "source"):
            if item.get(key):
                block["blendkit_" + key] = item[key]
        result["datablock"] = block.name
        results.append(result)
    bpy.context.view_layer.update()
    return results
