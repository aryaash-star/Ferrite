package dev.ferritelab.parity;
import com.google.gson.*;
import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.sounds.*;
import net.minecraft.util.RandomSource;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.damagesource.*;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.*;
import net.minecraft.world.level.gamerules.*;
import net.minecraft.world.level.gameevent.*;
import net.minecraft.world.phys.*;
/** Runs registered native landing/bounce methods with controlled observable providers. */
public final class VanillaBlockLandingOracle {
    static final class Stop extends RuntimeException {}
    static Object unsafe;static Method allocate;
    static <T>T make(Class<T> type){try{return type.cast(allocate.invoke(unsafe,type));}catch(Exception e){throw new AssertionError(e);}}
    static double number(JsonElement v){return Double.longBitsToDouble(Long.parseUnsignedLong(v.getAsString(),16));}
    static float single(JsonElement v){return Float.intBitsToFloat(Integer.parseUnsignedInt(v.getAsString(),16));}
    static String pos(BlockPos p){return p.getX()+" "+p.getY()+" "+p.getZ();}
    static String bounds(String label,AABB b){return String.format("%s %016x %016x %016x %016x %016x %016x",label,Double.doubleToLongBits(b.minX),Double.doubleToLongBits(b.minY),Double.doubleToLongBits(b.minZ),Double.doubleToLongBits(b.maxX),Double.doubleToLongBits(b.maxY),Double.doubleToLongBits(b.maxZ));}
    static AABB box(JsonElement v){var a=v.getAsJsonArray();return new AABB(number(a.get(0)),number(a.get(1)),number(a.get(2)),number(a.get(3)),number(a.get(4)),number(a.get(5)));}
    private static final SoundEvent HONEY_BLOCK_FALL_SOUND;
    private static final SoundEvent SHELF_MUSHROOM_BOUNCE_SOUND;
    private static final Class<?> ICICLE_BLOCK_CLASS;
    private static final Class<?> SHELF_MUSHROOM_BLOCK_CLASS;
    private static final Method BOUNCE_ON_METHOD;
    static {
        try {
            SoundEvent honeyFall;
            try {
                Object set = SoundEvents.class.getField("HONEY_BLOCK").get(null);
                honeyFall = VanillaGameplayFactsExporter.soundEvent(set, "fallSound", "getFallSound");
            } catch (NoSuchFieldException e) {
                honeyFall = (SoundEvent) SoundEvents.class.getField("HONEY_BLOCK_FALL").get(null);
            }
            HONEY_BLOCK_FALL_SOUND = honeyFall;
            SoundEvent shelf = null;
            try { shelf = (SoundEvent) SoundEvents.class.getField("SHELF_MUSHROOM_BOUNCE").get(null); } catch (NoSuchFieldException ignored) {}
            SHELF_MUSHROOM_BOUNCE_SOUND = shelf;
            Class<?> icicle = null;
            try { icicle = Class.forName("net.minecraft.world.level.block.IcicleBlock"); } catch (ClassNotFoundException ignored) {}
            ICICLE_BLOCK_CLASS = icicle;
            Class<?> mushroom = null;
            try { mushroom = Class.forName("net.minecraft.world.level.block.ShelfMushroomBlock"); } catch (ClassNotFoundException ignored) {}
            SHELF_MUSHROOM_BLOCK_CLASS = mushroom;
            Method bounce = null;
            try { bounce = Block.class.getMethod("bounceOn", Level.class, BlockState.class, BlockPos.class, Entity.class, double.class); } catch (NoSuchMethodException ignored) {}
            BOUNCE_ON_METHOD = bounce;
        } catch (ReflectiveOperationException e) {
            throw new ExceptionInInitializerError(e);
        }
    }
    static String sound(SoundEvent s){if(s==SoundEvents.HONEY_BLOCK_SLIDE)return "honey-slide";if(s==HONEY_BLOCK_FALL_SOUND)return "honey-fall";if(s==SoundEvents.TURTLE_EGG_BREAK)return "egg-break";if(SHELF_MUSHROOM_BOUNCE_SOUND!=null&&s==SHELF_MUSHROOM_BOUNCE_SOUND)return "mushroom";if(s==SoundEvents.GENERIC_SMALL_FALL)return "small";if(s==SoundEvents.GENERIC_BIG_FALL)return "big";throw new AssertionError(s);}
    static final class Data {
        JsonObject f;PrintWriter out;int calls;BlockState state;Sources sources;Rules rules;net.minecraft.server.MinecraftServer server;RandomSource random;List<Occupant> occupants;
        boolean flag(String name){return f.get(name).getAsBoolean();}
        void query(String s){out.println(s);if(calls++==f.get("fail").getAsInt())throw new Stop();}
        boolean damage(double distance,float multiplier,DamageSource source){query(String.format("damage %016x %08x %s",Double.doubleToLongBits(distance),Float.floatToIntBits(multiplier),source==sources.fall?"fall":source==sources.stalagmite?"stalagmite":"unknown"));return flag("damage");}
        void entitySound(SoundEvent s,float volume,float pitch){query(String.format("entity-sound %s %08x %08x",sound(s),Float.floatToIntBits(volume),Float.floatToIntBits(pitch)));}
        boolean set(BlockPos p,BlockState next,int flags){query("set "+pos(p)+" "+Block.getId(next)+" "+flags);if(flag("write"))state=next;return flag("write");}
        boolean destroy(BlockPos p,boolean drops){query("destroy "+pos(p)+" "+drops);if(flag("write"))state=Blocks.AIR.defaultBlockState();return flag("write");}
        void event(Holder<GameEvent> event,BlockPos p,GameEvent.Context c){query("event "+(event==GameEvent.BLOCK_CHANGE?"change":event==GameEvent.BLOCK_DESTROY?"destroy":"unknown")+" "+pos(p)+" "+Block.getId(c.affectedState())+" "+(c.sourceEntity()!=null));}
        void blockSound(Entity entity,BlockPos p,SoundEvent sound,SoundSource source,float volume,float pitch){if(entity!=null||source!=SoundSource.BLOCKS)throw new AssertionError();query(String.format("block-sound %s %s %08x %08x",pos(p),sound(sound),Float.floatToIntBits(volume),Float.floatToIntBits(pitch)));}
        List<Entity> entities(Entity excluded,AABB bounds){if(excluded!=null)throw new AssertionError();query(bounds("entities",bounds));return new ArrayList<Entity>(occupants);}
    }
    static final class Sources {
        DamageSources api; DamageSource fall, stalagmite;
    }
    static DamageSources newSources(Data d) throws Exception {
        return ParityData.proxyClass(DamageSources.class, Set.of("fall", "stalagmite"), (p, m, a) -> {
            switch (m.getName()) {
                case "fall" -> { d.query("fall-source"); return d.sources.fall; }
                case "stalagmite" -> { d.query("stalagmite-source"); return d.sources.stalagmite; }
                default -> throw new UnsupportedOperationException(m.getName());
            }
        });
    }
    static final class Rules extends GameRules {
        Data d;Rules(){super(net.minecraft.world.flag.FeatureFlagSet.of());}
        @SuppressWarnings("unchecked") @Override public <T>T get(GameRule<T> rule){if(rule!=GameRules.MOB_GRIEFING)throw new AssertionError();d.query("mob-griefing");return (T)Boolean.valueOf(d.flag("griefing"));}
    }
    private static final Set<String> LEVEL_METHODS = Set.of(
        "getGameRules", "isClientSide", "getRandom", "damageSources", "getServer",
        "playSound", "broadcastEntityEvent", "setBlock", "destroyBlock", "gameEvent",
        "levelEvent", "getEntities"
    );
    static net.minecraft.server.MinecraftServer newServer(Data d) throws Exception {
        return ParityData.proxyClass(net.minecraft.server.MinecraftServer.class, Set.of("isUnderSpawnProtection"), (p, m, a) -> {
            if (m.getName().equals("isUnderSpawnProtection")) {
                d.query("protection " + pos((BlockPos) a[1]));
                return d.flag("protected");
            }
            throw new UnsupportedOperationException(m.getName());
        });
    }
    static Level newWorld(Data d, boolean server) throws Exception {
        Class<? extends Level> cls = server ? net.minecraft.server.level.ServerLevel.class : Level.class;
        return ParityData.proxyClass(cls, LEVEL_METHODS, (p, m, a) -> {
            switch (m.getName()) {
                case "getGameRules" -> { d.query("rules"); return d.rules; }
                case "isClientSide" -> { d.query("client"); return d.flag("client"); }
                case "getRandom" -> { d.query("random"); return d.random; }
                case "damageSources" -> { d.query("level-sources"); return d.sources.api; }
                case "getServer" -> { d.query("server"); return d.server; }
                case "playSound" -> { d.blockSound((Entity) a[0], (BlockPos) a[1], (SoundEvent) a[2], (SoundSource) a[3], (float) a[4], (float) a[5]); return null; }
                case "broadcastEntityEvent" -> { d.query("broadcast " + (byte) a[1]); return null; }
                case "setBlock" -> { return d.set((BlockPos) a[0], (BlockState) a[1], (int) a[2]); }
                case "destroyBlock" -> { return d.destroy((BlockPos) a[0], (boolean) a[1]); }
                case "gameEvent" -> { d.event((Holder<GameEvent>) a[0], (BlockPos) a[1], (GameEvent.Context) a[2]); return null; }
                case "levelEvent" -> { d.query("level-event " + (int) a[0] + " " + pos((BlockPos) a[1]) + " " + (int) a[2]); return null; }
                case "getEntities" -> { return d.entities((Entity) a[0], (AABB) a[1]); }
                default -> throw new UnsupportedOperationException(m.getName());
            }
        });
    }
    static final class Other extends Marker {
        Data d;Other(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
    }
    static final class Living extends net.minecraft.world.entity.decoration.ArmorStand {
        Data d;Living(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
        @Override public Fallsounds getFallSounds(){d.query("fall-sounds");return new Fallsounds(SoundEvents.GENERIC_SMALL_FALL,SoundEvents.GENERIC_BIG_FALL);}
    }
    static final class Human extends Player {
        Data d;Human(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
        @Override public Fallsounds getFallSounds(){d.query("fall-sounds");return new Fallsounds(SoundEvents.GENERIC_SMALL_FALL,SoundEvents.GENERIC_BIG_FALL);}
        @Override public GameType gameMode(){return GameType.SURVIVAL;}
    }
    static final class Undead extends net.minecraft.world.entity.monster.zombie.Zombie {
        Data d;Undead(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
        @Override public Fallsounds getFallSounds(){d.query("fall-sounds");return new Fallsounds(SoundEvents.GENERIC_SMALL_FALL,SoundEvents.GENERIC_BIG_FALL);}
    }
    static final class Reptile extends net.minecraft.world.entity.animal.turtle.Turtle {
        Data d;Reptile(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
        @Override public Fallsounds getFallSounds(){d.query("fall-sounds");return new Fallsounds(SoundEvents.GENERIC_SMALL_FALL,SoundEvents.GENERIC_BIG_FALL);}
    }
    static final class Flying extends net.minecraft.world.entity.ambient.Bat {
        Data d;Flying(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
        @Override public Fallsounds getFallSounds(){d.query("fall-sounds");return new Fallsounds(SoundEvents.GENERIC_SMALL_FALL,SoundEvents.GENERIC_BIG_FALL);}
    }
    static final class Item extends net.minecraft.world.entity.item.ItemEntity {
        Data d;Item(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
    }
    static final class Tnt extends net.minecraft.world.entity.item.PrimedTnt {
        Data d;Tnt(){super(null,null);}
        @Override public boolean causeFallDamage(double distance,float multiplier,DamageSource source){return d.damage(distance,multiplier,source);}
        @Override public boolean isSuppressingBounce(){d.query("suppress");return d.flag("suppress");}
        @Override public DamageSources damageSources(){d.query("entity-sources");return d.sources.api;}
        @Override public void playSound(SoundEvent s,float volume,float pitch){d.entitySound(s,volume,pitch);}
    }
    static final class Occupant extends Marker {
        Data d;int id;Occupant(){super(null,null);}
        @Override public void teleportRelative(double x,double y,double z){d.query(String.format("teleport %d %016x %016x %016x",id,Double.doubleToLongBits(x),Double.doubleToLongBits(y),Double.doubleToLongBits(z)));setBoundingBox(getBoundingBox().move(x,y,z));if(d.flag("mutate")&&id+1<d.occupants.size()){var next=d.occupants.get(id+1);next.setBoundingBox(next.getBoundingBox().move(0,.125,0));}}
    }
    static void export(Path dir)throws Exception {
        VanillaCollisionOracle.main(new String[]{"generate",dir.toString()});VanillaMovementRegistryOracle.export(dir);
        var definitions=new JsonObject();var metadata=new JsonArray();Field base=null;try{base=FarmlandBlock.class.getDeclaredField("baseBlock");base.setAccessible(true);}catch(NoSuchFieldException ignored){}var soundSets=VanillaGameplayFactsExporter.loadSoundSets();
        var owners=new HashSet<Class<?>>(List.of(Block.class,HayBlock.class,HoneyBlock.class,SlimeBlock.class,PowderSnowBlock.class,PointedDripstoneBlock.class,FarmlandBlock.class,TurtleEggBlock.class));
        if(ICICLE_BLOCK_CLASS!=null)owners.add(ICICLE_BLOCK_CLASS);
        for(var block:BuiltInRegistries.BLOCK){var owner=block.getClass().getMethod("fallOn",Level.class,BlockState.class,BlockPos.class,Entity.class,double.class).getDeclaringClass();if(!owners.contains(owner))owner=Block.class;var bounce=BOUNCE_ON_METHOD!=null?block.getClass().getMethod("bounceOn",Level.class,BlockState.class,BlockPos.class,Entity.class,double.class).getDeclaringClass():Block.class;var entry=new JsonObject();entry.addProperty("fall",(owner==ICICLE_BLOCK_CLASS?PointedDripstoneBlock.class:owner).getSimpleName());entry.addProperty("bounce",SHELF_MUSHROOM_BLOCK_CLASS!=null&&bounce==SHELF_MUSHROOM_BLOCK_CLASS);if(owner==FarmlandBlock.class)entry.addProperty("base",base!=null?BuiltInRegistries.BLOCK.getKey((Block)base.get(block)).toString():"minecraft:dirt");if(owner==HoneyBlock.class){var type=VanillaGameplayFactsExporter.stateSound(block.defaultBlockState(),soundSets);entry.addProperty("volume",String.format("%08x",Float.floatToIntBits(VanillaGameplayFactsExporter.soundVolume(type))));entry.addProperty("pitch",String.format("%08x",Float.floatToIntBits(VanillaGameplayFactsExporter.soundPitch(type))));}definitions.add(BuiltInRegistries.BLOCK.getKey(block).toString(),entry);}
        for(var state:Block.BLOCK_STATE_REGISTRY){var row=new JsonObject();row.addProperty("id",Block.getId(state));row.addProperty("name",BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString());metadata.add(row);}
        Files.writeString(dir.resolve("landing-definitions.json"),definitions.toString());Files.writeString(dir.resolve("landing-states.json"),metadata.toString());
    }
    public static void main(String[] args)throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();net.minecraft.server.Bootstrap.bootStrap();Path dir=Path.of(args[1]);if(args[0].equals("export")){export(dir);return;}
        var allocator=Class.forName("sun.misc.Unsafe");var field=allocator.getDeclaredField("theUnsafe");field.setAccessible(true);unsafe=field.get(null);allocate=allocator.getMethod("allocateInstance",Class.class);var dimensions=Entity.class.getDeclaredField("dimensions");dimensions.setAccessible(true);
        var kinds=new Class<?>[]{Other.class,Living.class,Human.class,Undead.class,Reptile.class,Flying.class,Item.class,Tnt.class};
        try(var out=new PrintWriter(Files.newBufferedWriter(dir.resolve(args[0]+".txt")));var lines=Files.lines(dir.resolve("inputs.txt"))){for(var line:(Iterable<String>)lines::iterator){
            var f=JsonParser.parseString(line).getAsJsonObject();var d=new Data();d.f=f;d.out=out;d.state=Block.stateById(f.get("state").getAsInt());d.sources=new Sources();d.sources.api=newSources(d);d.sources.fall=make(DamageSource.class);d.sources.stalagmite=make(DamageSource.class);d.rules=make(Rules.class);d.rules.d=d;d.server=newServer(d);
            d.random=(RandomSource)Proxy.newProxyInstance(RandomSource.class.getClassLoader(),new Class<?>[]{RandomSource.class},(proxy,method,values)->{if(method.getName().equals("nextFloat")){d.query("float");return single(f.get("random_float"));}if(method.getName().equals("nextInt")&&values.length==1){d.query("int "+values[0]);return f.get("random_int").getAsInt();}throw new AssertionError(method);});
            Level world=newWorld(d,d.flag("server"));
            var kind=kinds[f.get("kind").getAsInt()];var entity=(Entity)make(kind);var dataField=kind.getDeclaredField("d");dataField.set(entity,d);dimensions.set(entity,EntityDimensions.scalable(single(f.get("width")),single(f.get("height"))));d.occupants=new ArrayList<>();for(var box:f.getAsJsonArray("entities")){var e=make(Occupant.class);e.d=d;e.id=d.occupants.size();e.setBoundingBox(box(box));d.occupants.add(e);}
            var p=f.getAsJsonArray("position");var position=new BlockPos(p.get(0).getAsInt(),p.get(1).getAsInt(),p.get(2).getAsInt());var state=d.state;
            try{if(d.flag("bounce")){if(BOUNCE_ON_METHOD!=null){try{BOUNCE_ON_METHOD.invoke(state.getBlock(),world,state,position,entity,number(f.get("distance")));}catch(InvocationTargetException ite){if(ite.getCause()instanceof RuntimeException re)throw re;throw ite;}}}else state.getBlock().fallOn(world,state,position,entity,number(f.get("distance")));out.println("ok");}catch(Stop e){out.println("error");}
            out.println("state "+Block.getId(d.state));for(var e:d.occupants)out.println(bounds("final "+e.id,e.getBoundingBox()));out.println("queries "+d.calls);
        }}
    }
}
