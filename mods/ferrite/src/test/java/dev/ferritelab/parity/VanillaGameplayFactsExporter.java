package dev.ferritelab.parity;

import com.google.gson.*;
import com.mojang.serialization.JsonOps;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.phys.shapes.BooleanOp;
import net.minecraft.world.phys.shapes.Shapes;

/**
 * Original exporter of per-state gameplay facts read through vanilla's own accessors:
 * light, hardness, sounds and tool requirements. Item components come from the
 * vanilla data generator's component reports.
 */
public final class VanillaGameplayFactsExporter {
    private static final Class<?> BLOCK_SOUND_SET_CLASS;
    private static final Object BLOCK_SOUND_SET_EMPTY;
    private static final java.lang.reflect.Method STATE_GET_SOUNDS;
    private static final java.lang.reflect.Method STATE_GET_SOUND_TYPE;
    static {
        Class<?> cls = null;
        Object empty = null;
        java.lang.reflect.Method getSounds = null;
        java.lang.reflect.Method getSoundType = null;
        try {
            cls = Class.forName("net.minecraft.world.level.block.sounds.BlockSoundSet");
            empty = cls.getField("EMPTY").get(null);
            getSounds = net.minecraft.world.level.block.state.BlockBehaviour.BlockStateBase.class.getMethod("getSounds");
        } catch (ReflectiveOperationException e) {
            cls = null;
            try {
                getSoundType = net.minecraft.world.level.block.state.BlockBehaviour.BlockStateBase.class.getMethod("getSoundType");
            } catch (NoSuchMethodException ex) {
                throw new ExceptionInInitializerError(ex);
            }
        }
        BLOCK_SOUND_SET_CLASS = cls;
        BLOCK_SOUND_SET_EMPTY = empty;
        STATE_GET_SOUNDS = getSounds;
        STATE_GET_SOUND_TYPE = getSoundType;
    }

    @SuppressWarnings("unchecked")
    static java.util.Map<Object, Object> loadSoundSets() throws Exception {
        if (BLOCK_SOUND_SET_CLASS == null) {
            return java.util.Collections.emptyMap();
        }
        var repo = net.minecraft.server.packs.repository.ServerPacksSource.createVanillaTrustedRepository();
        repo.reload();
        repo.setSelected(java.util.List.of("vanilla"));
        var resources = new net.minecraft.server.packs.resources.MultiPackResourceManager(
            net.minecraft.server.packs.PackType.SERVER_DATA, repo.openAllSelected());
        var ops = net.minecraft.core.RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY)
            .createSerializationContext(JsonOps.INSTANCE);
        var registryKey = (net.minecraft.resources.ResourceKey<net.minecraft.core.Registry<Object>>)
            net.minecraft.core.registries.Registries.class.getField("BLOCK_SOUND_SET").get(null);
        var codec = (com.mojang.serialization.Codec<Object>) BLOCK_SOUND_SET_CLASS.getField("DIRECT_CODEC").get(null);
        var map = new java.util.HashMap<Object, Object>();
        java.util.Map<net.minecraft.resources.Identifier, net.minecraft.server.packs.resources.Resource> entries;
        try {
            Class<?> selectorClass = Class.forName("net.minecraft.server.packs.resources.ResourceManager$Selector");
            Object selector = java.lang.reflect.Proxy.newProxyInstance(
                selectorClass.getClassLoader(),
                new Class<?>[]{selectorClass},
                (p, m, a) -> a != null && a.length == 1 && a[0] instanceof net.minecraft.resources.Identifier id
                    && id.getPath().endsWith(".json"));
            entries = (java.util.Map<net.minecraft.resources.Identifier, net.minecraft.server.packs.resources.Resource>)
                resources.getClass().getMethod("listResources", String.class, selectorClass)
                    .invoke(resources, "block_sound_set", selector);
        } catch (ClassNotFoundException e) {
            entries = (java.util.Map<net.minecraft.resources.Identifier, net.minecraft.server.packs.resources.Resource>)
                resources.getClass().getMethod("listResources", String.class, java.util.function.Predicate.class)
                    .invoke(resources, "block_sound_set",
                        (java.util.function.Predicate<net.minecraft.resources.Identifier>) id -> id.getPath().endsWith(".json"));
        }
        for (var entry : entries.entrySet()) {
            var id = entry.getKey();
            String path = id.getPath();
            String name = path.substring("block_sound_set/".length(), path.length() - ".json".length());
            var key = net.minecraft.resources.ResourceKey.create(
                registryKey,
                net.minecraft.resources.Identifier.fromNamespaceAndPath(id.getNamespace(), name));
            try (var reader = entry.getValue().openAsReader()) {
                map.put(key, codec.parse(ops, JsonParser.parseReader(reader)).getOrThrow());
            }
        }
        return map;
    }

    static boolean isSoundObject(Object v) {
        if (BLOCK_SOUND_SET_CLASS != null && BLOCK_SOUND_SET_CLASS.isInstance(v)) return true;
        return v != null && v.getClass().getName().equals("net.minecraft.world.level.block.SoundType");
    }

    static JsonObject soundSummaryJson(Object sound) {
        try {
            var o = new JsonObject();
            if (BLOCK_SOUND_SET_CLASS != null && BLOCK_SOUND_SET_CLASS.isInstance(sound)) {
                o.addProperty("volume", (float) BLOCK_SOUND_SET_CLASS.getMethod("volume").invoke(sound));
                o.addProperty("pitch", (float) BLOCK_SOUND_SET_CLASS.getMethod("pitch").invoke(sound));
                ((java.util.Optional<?>) BLOCK_SOUND_SET_CLASS.getMethod("breakSound").invoke(sound))
                    .ifPresent(h -> o.addProperty("break", ((SoundEvent) ((net.minecraft.core.Holder<?>) h).value()).location().toString()));
                ((java.util.Optional<?>) BLOCK_SOUND_SET_CLASS.getMethod("placeSound").invoke(sound))
                    .ifPresent(h -> o.addProperty("place", ((SoundEvent) ((net.minecraft.core.Holder<?>) h).value()).location().toString()));
            } else {
                Class<?> c = sound.getClass();
                o.addProperty("volume", (float) c.getMethod("getVolume").invoke(sound));
                o.addProperty("pitch", (float) c.getMethod("getPitch").invoke(sound));
                o.addProperty("break", ((SoundEvent) c.getMethod("getBreakSound").invoke(sound)).location().toString());
                o.addProperty("place", ((SoundEvent) c.getMethod("getPlaceSound").invoke(sound)).location().toString());
            }
            return o;
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    static Object stateSound(net.minecraft.world.level.block.state.BlockState state, java.util.Map<?, ?> soundSets) {
        try {
            if (BLOCK_SOUND_SET_CLASS != null) {
                return ((java.util.Optional<?>) STATE_GET_SOUNDS.invoke(state)).<Object>map(soundSets::get).orElse(BLOCK_SOUND_SET_EMPTY);
            }
            return STATE_GET_SOUND_TYPE.invoke(state);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    static float soundVolume(Object sound) {
        try {
            return (float) (BLOCK_SOUND_SET_CLASS != null
                ? BLOCK_SOUND_SET_CLASS.getMethod("volume").invoke(sound)
                : sound.getClass().getMethod("getVolume").invoke(sound));
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    static float soundPitch(Object sound) {
        try {
            return (float) (BLOCK_SOUND_SET_CLASS != null
                ? BLOCK_SOUND_SET_CLASS.getMethod("pitch").invoke(sound)
                : sound.getClass().getMethod("getPitch").invoke(sound));
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    static SoundEvent soundEvent(Object sound, String setMethod, String typeMethod) {
        if (sound == null) return null;
        try {
            if (sound.getClass().getName().equals("net.minecraft.world.level.block.SoundType")) {
                return (SoundEvent) sound.getClass().getMethod(typeMethod).invoke(sound);
            }
            Object value = sound.getClass().getMethod(setMethod).invoke(sound);
            if (value instanceof java.util.Optional<?> opt) {
                value = opt.orElse(null);
            }
            if (value instanceof net.minecraft.core.Holder<?> holder) {
                value = holder.value();
            }
            return (SoundEvent) value;
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    private static JsonObject sound(SoundEvent event) {
        var result = new JsonObject();
        if (event != null) result.addProperty("id", event.location().toString());
        return result;
    }

    /** Writes each state as it is read: the whole file (56 MB) never sits in memory. */
    private static void states(Gson gson, com.google.gson.stream.JsonWriter out, java.util.Map<?, ?> soundSets) throws java.io.IOException {
        var level = EmptyBlockGetter.INSTANCE;
        for (var state : Block.BLOCK_STATE_REGISTRY) {
            var o = new JsonObject();
            var block = state.getBlock();
            o.addProperty("id", Block.getId(state));
            o.addProperty("emission", state.getLightEmission());
            o.addProperty("dampening", state.getLightDampening());
            o.addProperty("skylight_down", state.propagatesSkylightDown());
            o.addProperty("shape_occlusion", state.useShapeForLightOcclusion());
            o.addProperty("can_occlude", state.canOcclude());
            o.addProperty("solid_render", state.isSolidRender());
            o.addProperty("hardness", state.getDestroySpeed(level, BlockPos.ZERO));
            o.addProperty("requires_tool", state.requiresCorrectToolForDrops());
            o.addProperty("replaceable", state.canBeReplaced());
            o.addProperty("random_ticks", state.isRandomlyTicking());
            o.addProperty("block_entity", state.hasBlockEntity());
            o.addProperty("render_shape", state.getRenderShape().name());
            o.addProperty("liquid", state.liquid());
            o.addProperty("ignited_by_lava", state.ignitedByLava());
            o.addProperty("push", state.getPistonPushReaction().name());
            o.addProperty("offset", state.hasOffsetFunction());
            o.addProperty("full_collision", state.isCollisionShapeFullBlock(level, BlockPos.ZERO));
            o.addProperty("map_color", state.getMapColor(level, BlockPos.ZERO).col);
            // The outline (selection) shape without the random offset, as boxes
            // for picking and as the edges LevelRenderer draws.
            var offset = state.getOffset(BlockPos.ZERO);
            var shape = state.getShape(level, BlockPos.ZERO);
            // Some offset models (e.g. tall flowers) have an unshifted outline.
            boolean outlineOffset = state.hasOffsetFunction() && Shapes.joinIsNotEmpty(
                shape, state.getShape(level, new BlockPos(17, 0, 29)), BooleanOp.NOT_SAME);
            o.addProperty("outline_offset", outlineOffset);
            if (outlineOffset) shape = shape.move(-offset.x, -offset.y, -offset.z);
            var boxes = new JsonArray();
            for (var box : shape.toAabbs()) {
                var b = new JsonArray();
                for (double v : new double[] {box.minX, box.minY, box.minZ, box.maxX, box.maxY, box.maxZ}) b.add(v);
                boxes.add(b);
            }
            o.add("outline", boxes);
            var edges = new JsonArray();
            shape.forAllEdges((x0, y0, z0, x1, y1, z1) -> {
                var e = new JsonArray();
                for (double v : new double[] {x0, y0, z0, x1, y1, z1}) e.add(v);
                edges.add(e);
            });
            o.add("outline_edges", edges);
            o.addProperty("friction", block.getFriction());
            o.addProperty("speed_factor", block.getSpeedFactor());
            o.addProperty("jump_factor", block.getJumpFactor());
            o.addProperty("explosion_resistance", block.getExplosionResistance());
            o.addProperty("item", BuiltInRegistries.ITEM.getKey(block.asItem()).toString());
            var sound = stateSound(state, soundSets);
            var sounds = new JsonObject();
            sounds.addProperty("volume", soundVolume(sound));
            sounds.addProperty("pitch", soundPitch(sound));
            sounds.add("break", sound(soundEvent(sound, "breakSound", "getBreakSound")));
            sounds.add("step", sound(soundEvent(sound, "stepSound", "getStepSound")));
            sounds.add("place", sound(soundEvent(sound, "placeSound", "getPlaceSound")));
            sounds.add("hit", sound(soundEvent(sound, "hitSound", "getHitSound")));
            sounds.add("fall", sound(soundEvent(sound, "fallSound", "getFallSound")));
            o.add("sound", sounds);
            gson.toJson(o, out);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        // The same bytes Gson.toJson(JsonElement) gives for {"states": [...]}.
        var gson = new Gson();
        // Streamed beside the target and moved over it when whole: a run stopped halfway leaves
        // no short file for the next preparation to keep.
        var target = Path.of(args[0]);
        var partial = target.resolveSibling(target.getFileName() + ".partial");
        var soundSets = loadSoundSets();
        try (var out = gson.newJsonWriter(Files.newBufferedWriter(partial, StandardCharsets.UTF_8))) {
            out.beginObject().name("states").beginArray();
            states(gson, out, soundSets);
            out.endArray().endObject();
        }
        Files.move(partial, target, StandardCopyOption.REPLACE_EXISTING);
    }
}
