package dev.ferritelab.parity;

import java.lang.classfile.ClassFile;
import java.lang.classfile.TypeKind;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.*;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.*;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.RegistryOps;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.Level;

/**
 * Shared set-up for the interaction/inventory parity oracles: the vanilla data
 * pack loaded into registries (as the server does), an NBT registry ops, a
 * stand-in ServerLevel that only answers registryAccess, and canonical text
 * for item stacks and NBT so both sides print comparable lines.
 */
public final class ParityData {
    public static HolderLookup.Provider lookup;
    public static RegistryAccess access;
    public static RegistryOps<Tag> ops;
    public static ServerLevel level;
    /** The loot tables of the vanilla data pack. */
    public static ReloadableServerRegistries.Holder loot;

    public static RegistryLayer worldLayer() {
        try {
            return RegistryLayer.valueOf("WORLD");
        } catch (IllegalArgumentException e) {
            return RegistryLayer.valueOf("WORLDGEN");
        }
    }

    @SuppressWarnings("unchecked")
    public static List<RegistryDataLoader.RegistryData<?>> worldRegistries() throws ReflectiveOperationException {
        try {
            return (List<RegistryDataLoader.RegistryData<?>>) RegistryDataLoader.class.getField("WORLD_REGISTRIES").get(null);
        } catch (NoSuchFieldException e) {
            return (List<RegistryDataLoader.RegistryData<?>>) RegistryDataLoader.class.getField("WORLDGEN_REGISTRIES").get(null);
        }
    }

    private static final AtomicInteger PROXY_SEQ = new AtomicInteger();

    private static ClassDesc desc(Class<?> c) {
        if (c.isArray()) return desc(c.getComponentType()).arrayType();
        if (c.isPrimitive()) {
            if (c == void.class) return ConstantDescs.CD_void;
            if (c == boolean.class) return ConstantDescs.CD_boolean;
            if (c == byte.class) return ConstantDescs.CD_byte;
            if (c == short.class) return ConstantDescs.CD_short;
            if (c == char.class) return ConstantDescs.CD_char;
            if (c == int.class) return ConstantDescs.CD_int;
            if (c == long.class) return ConstantDescs.CD_long;
            if (c == float.class) return ConstantDescs.CD_float;
            if (c == double.class) return ConstantDescs.CD_double;
        }
        return ClassDesc.of(c.getName());
    }

    private static Class<?> boxed(Class<?> p) {
        if (p == boolean.class) return Boolean.class;
        if (p == byte.class) return Byte.class;
        if (p == short.class) return Short.class;
        if (p == char.class) return Character.class;
        if (p == int.class) return Integer.class;
        if (p == long.class) return Long.class;
        if (p == float.class) return Float.class;
        if (p == double.class) return Double.class;
        return p;
    }

    private static String unboxMethod(Class<?> p) {
        if (p == boolean.class) return "booleanValue";
        if (p == byte.class) return "byteValue";
        if (p == short.class) return "shortValue";
        if (p == char.class) return "charValue";
        if (p == int.class) return "intValue";
        if (p == long.class) return "longValue";
        if (p == float.class) return "floatValue";
        if (p == double.class) return "doubleValue";
        throw new AssertionError(p);
    }

    /** Allocates a dynamic subclass of {@code superClass} (without running its constructor) that routes {@code methodNames} to {@code handler}. */
    @SuppressWarnings("unchecked")
    public static <T> T proxyClass(Class<T> superClass, Set<String> methodNames, InvocationHandler handler) throws Exception {
        var targets = new ArrayList<Method>();
        var seen = new HashSet<String>();
        for (Class<?> c = superClass; c != null && c != Object.class; c = c.getSuperclass()) {
            for (Method m : c.getDeclaredMethods()) {
                int mod = m.getModifiers();
                if (Modifier.isStatic(mod) || Modifier.isFinal(mod) || Modifier.isPrivate(mod)) continue;
                if (!methodNames.contains(m.getName())) continue;
                var sig = new StringBuilder(m.getName()).append('(');
                for (Class<?> p : m.getParameterTypes()) sig.append(p.getName()).append(',');
                if (seen.add(sig.toString())) {
                    m.setAccessible(true);
                    targets.add(m);
                }
            }
        }
        String name = "dev.ferritelab.parity.$Proxy_" + superClass.getSimpleName() + "_" + PROXY_SEQ.incrementAndGet();
        ClassDesc thisDesc = ClassDesc.of(name);
        ClassDesc superDesc = desc(superClass);
        ClassDesc handlerDesc = desc(InvocationHandler.class);
        ClassDesc methodDesc = desc(Method.class);
        ClassDesc methodsDesc = methodDesc.arrayType();
        byte[] bytes = ClassFile.of().build(thisDesc, cb -> {
            cb.withFlags(ClassFile.ACC_PUBLIC | ClassFile.ACC_FINAL);
            cb.withSuperclass(superDesc);
            cb.withField("handler", handlerDesc, ClassFile.ACC_PUBLIC);
            cb.withField("methods", methodsDesc, ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC);
            for (int idx = 0; idx < targets.size(); idx++) {
                Method m = targets.get(idx);
                Class<?>[] params = m.getParameterTypes();
                Class<?> ret = m.getReturnType();
                ClassDesc[] paramDescs = new ClassDesc[params.length];
                for (int i = 0; i < params.length; i++) paramDescs[i] = desc(params[i]);
                MethodTypeDesc mtd = MethodTypeDesc.of(desc(ret), paramDescs);
                int methodIndex = idx;
                cb.withMethodBody(m.getName(), mtd, ClassFile.ACC_PUBLIC, code -> {
                    code.aload(0);
                    code.getfield(thisDesc, "handler", handlerDesc);
                    code.aload(0);
                    code.getstatic(thisDesc, "methods", methodsDesc);
                    code.loadConstant(methodIndex);
                    code.aaload();
                    if (params.length == 0) {
                        code.aconst_null();
                    } else {
                        code.loadConstant(params.length);
                        code.anewarray(ConstantDescs.CD_Object);
                        int slot = 1;
                        for (int i = 0; i < params.length; i++) {
                            code.dup();
                            code.loadConstant(i);
                            Class<?> p = params[i];
                            TypeKind tk = TypeKind.from(desc(p));
                            if (p.isPrimitive()) {
                                code.loadLocal(tk, slot);
                                ClassDesc boxDesc = desc(boxed(p));
                                code.invokestatic(boxDesc, "valueOf", MethodTypeDesc.of(boxDesc, desc(p)));
                            } else {
                                code.aload(slot);
                            }
                            code.aastore();
                            slot += tk.slotSize();
                        }
                    }
                    code.invokeinterface(handlerDesc, "invoke", MethodTypeDesc.of(
                        ConstantDescs.CD_Object, ConstantDescs.CD_Object, methodDesc, ConstantDescs.CD_Object.arrayType()));
                    if (ret == void.class) {
                        code.pop();
                        code.return_();
                    } else if (ret.isPrimitive()) {
                        ClassDesc boxDesc = desc(boxed(ret));
                        code.checkcast(boxDesc);
                        code.invokevirtual(boxDesc, unboxMethod(ret), MethodTypeDesc.of(desc(ret)));
                        code.return_(TypeKind.from(desc(ret)));
                    } else {
                        if (ret != Object.class) code.checkcast(desc(ret));
                        code.areturn();
                    }
                });
            }
        });
        Class<?> proxyCls = MethodHandles.lookup().defineClass(bytes);
        proxyCls.getField("methods").set(null, targets.toArray(new Method[0]));
        var unsafeField = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        unsafeField.setAccessible(true);
        Object unsafe = unsafeField.get(null);
        T inst = (T) unsafe.getClass().getMethod("allocateInstance", Class.class).invoke(unsafe, proxyCls);
        proxyCls.getField("handler").set(inst, handler);
        return inst;
    }

    public static void init() throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var repo = ServerPacksSource.createVanillaTrustedRepository();
        repo.reload();
        repo.setSelected(List.of("vanilla"));
        var resources = new MultiPackResourceManager(PackType.SERVER_DATA, repo.openAllSelected());
        var layers = RegistryLayer.createRegistryAccess();
        var staticTags = TagLoader.loadTagsForExistingRegistries(resources, layers.getLayer(RegistryLayer.STATIC));
        var worldLayer = worldLayer();
        var context = TagLoader.buildUpdatedLookups(layers.getAccessForLoading(worldLayer), staticTags);
        RegistryAccess.Frozen world = RegistryDataLoader.load(resources, context, worldRegistries(), Runnable::run).join();
        var worldLayers = layers.replaceFrom(worldLayer, world);
        var loaded = ReloadableServerRegistries.reload(worldLayers, staticTags, resources, Runnable::run).join();
        loot = new ReloadableServerRegistries.Holder(loaded.lookupWithUpdatedTags());
        lookup = loaded.lookupWithUpdatedTags();
        var components = BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup);
        staticTags.forEach(Registry.PendingTags::apply);
        components.forEach(net.minecraft.core.component.DataComponentInitializers.PendingComponents::apply);
        access = loaded.layers().compositeAccess();
        ops = lookup.createSerializationContext(NbtOps.INSTANCE);
        var unsafeField = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        unsafeField.setAccessible(true);
        Object unsafe = unsafeField.get(null);
        level = (ServerLevel) unsafe.getClass().getMethod("allocateInstance", Class.class).invoke(unsafe, ServerLevel.class);
        Field registryAccess = Level.class.getDeclaredField("registryAccess");
        registryAccess.setAccessible(true);
        long offset = (long) unsafe.getClass().getMethod("objectFieldOffset", Field.class).invoke(unsafe, registryAccess);
        unsafe.getClass().getMethod("putObject", Object.class, long.class, Object.class).invoke(unsafe, level, offset, access);
    }

    /** "-" is the empty stack; otherwise ItemStack.CODEC over SNBT. */
    public static ItemStack stack(String snbt) throws Exception {
        if (snbt.equals("-")) return ItemStack.EMPTY;
        Tag tag = TagParser.parseCompoundFully(snbt);
        return ItemStack.CODEC.parse(ops, tag).getOrThrow();
    }

    public static String canon(ItemStack stack) {
        if (stack == null || stack.isEmpty()) return "-";
        Tag tag = ItemStack.CODEC.encodeStart(ops, stack).getOrThrow();
        return canon(tag);
    }

    /** Sorted-key, type-annotated text of an NBT tag. */
    public static String canon(Tag tag) {
        StringBuilder out = new StringBuilder();
        canon(tag, out);
        return out.toString();
    }

    private static void canon(Tag tag, StringBuilder out) {
        switch (tag) {
            case ByteTag t -> out.append(t.value()).append('b');
            case ShortTag t -> out.append(t.value()).append('s');
            case IntTag t -> out.append(t.value());
            case LongTag t -> out.append(t.value()).append('L');
            case FloatTag t -> out.append(t.value()).append('f');
            case DoubleTag t -> out.append(t.value()).append('d');
            case StringTag t -> out.append('"').append(t.value().replace("\\", "\\\\").replace("\"", "\\\"")).append('"');
            case ByteArrayTag t -> {
                out.append("[B;");
                byte[] a = t.getAsByteArray();
                for (int i = 0; i < a.length; i++) out.append(i > 0 ? "," : "").append(a[i]);
                out.append(']');
            }
            case IntArrayTag t -> {
                out.append("[I;");
                int[] a = t.getAsIntArray();
                for (int i = 0; i < a.length; i++) out.append(i > 0 ? "," : "").append(a[i]);
                out.append(']');
            }
            case LongArrayTag t -> {
                out.append("[L;");
                long[] a = t.getAsLongArray();
                for (int i = 0; i < a.length; i++) out.append(i > 0 ? "," : "").append(a[i]);
                out.append(']');
            }
            case ListTag t -> {
                out.append('[');
                for (int i = 0; i < t.size(); i++) {
                    if (i > 0) out.append(',');
                    canon(t.get(i), out);
                }
                out.append(']');
            }
            case CompoundTag t -> {
                out.append('{');
                boolean first = true;
                for (String key : new TreeSet<>(t.keySet())) {
                    if (!first) out.append(',');
                    first = false;
                    out.append(key).append(':');
                    canon(t.get(key), out);
                }
                out.append('}');
            }
            default -> throw new IllegalStateException(tag.toString());
        }
    }
}
