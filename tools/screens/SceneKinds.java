package screens;

import net.minecraft.entity.EnderCrystalEntity;
import net.minecraft.entity.EnderEyeEntity;
import net.minecraft.entity.Entity;
import net.minecraft.entity.FishingBobberEntity;
import net.minecraft.entity.decoration.ItemFrameEntity;
import net.minecraft.entity.decoration.LeadKnotEntity;
import net.minecraft.entity.living.mob.monster.boss.WitherEntity;
import net.minecraft.entity.projectile.WitherSkullEntity;
import net.minecraft.entity.vehicle.BoatEntity;
import net.minecraft.entity.vehicle.MinecartEntity;
import net.minecraft.entity.vehicle.TntMinecartEntity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.mob.IronGolemEntity;
import net.minecraft.entity.living.mob.SnowGolemEntity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.entity.living.mob.ambient.BatEntity;
import net.minecraft.entity.living.mob.monster.BlazeEntity;
import net.minecraft.entity.living.mob.monster.CaveSpiderEntity;
import net.minecraft.entity.living.mob.monster.CreeperEntity;
import net.minecraft.entity.living.mob.monster.EndermanEntity;
import net.minecraft.entity.living.mob.monster.GhastEntity;
import net.minecraft.entity.living.mob.monster.MagmaCubeEntity;
import net.minecraft.entity.living.mob.monster.SilverfishEntity;
import net.minecraft.entity.living.mob.monster.SkeletonEntity;
import net.minecraft.entity.living.mob.monster.SlimeEntity;
import net.minecraft.entity.living.mob.monster.SpiderEntity;
import net.minecraft.entity.living.mob.monster.WitchEntity;
import net.minecraft.entity.living.mob.monster.ZombieEntity;
import net.minecraft.entity.living.mob.monster.ZombiePigmanEntity;
import net.minecraft.entity.living.mob.passive.PassiveEntity;
import net.minecraft.entity.living.mob.passive.VillagerEntity;
import net.minecraft.entity.living.mob.passive.animal.ChickenEntity;
import net.minecraft.client.entity.living.player.RemoteClientPlayerEntity;
import net.minecraft.entity.ExperienceOrbEntity;
import net.minecraft.entity.ItemEntity;
import net.minecraft.entity.FallingBlockEntity;
import net.minecraft.entity.PrimedTntEntity;
import net.minecraft.entity.decoration.PaintingEntity;
import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.entity.projectile.EggEntity;
import net.minecraft.entity.projectile.EnderPearlEntity;
import net.minecraft.entity.projectile.ExperienceBottleEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.PotionEntity;
import net.minecraft.entity.projectile.SmallFireballEntity;
import net.minecraft.entity.projectile.SnowballEntity;
import net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.entity.living.mob.passive.animal.CowEntity;
import net.minecraft.entity.living.mob.passive.animal.MooshroomEntity;
import net.minecraft.entity.living.mob.passive.animal.PigEntity;
import net.minecraft.entity.living.mob.passive.animal.SheepEntity;
import net.minecraft.entity.living.mob.passive.animal.tameable.OcelotEntity;
import net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity;
import net.minecraft.entity.living.mob.water.SquidEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.world.World;

/** The per-kind construction and pinning of scene entities (see {@link SceneEntities}). */
final class SceneKinds {
    private SceneKinds() {}

    static Entity build(World w, SceneEntities.Spec s) {
        switch (s.kind) {
            case "pig":
                return new PigEntity(w);
            case "cow":
                return new CowEntity(w);
            case "mooshroom":
                return new MooshroomEntity(w);
            case "sheep":
                return new SheepEntity(w);
            case "chicken":
                return new ChickenEntity(w);
            case "wolf":
                return new WolfEntity(w);
            case "zombie":
                return new ZombieEntity(w);
            case "pigman":
                return new ZombiePigmanEntity(w);
            case "skeleton":
                return new SkeletonEntity(w);
            case "creeper":
                return new CreeperEntity(w);
            case "spider":
                return new SpiderEntity(w);
            case "cavespider":
                return new CaveSpiderEntity(w);
            case "silverfish":
                return new SilverfishEntity(w);
            case "witch":
                return new WitchEntity(w);
            case "ocelot":
                return new OcelotEntity(w);
            case "slime":
                return new SlimeEntity(w);
            case "magmacube":
                return new MagmaCubeEntity(w);
            case "enderman":
                return new EndermanEntity(w);
            case "ghast":
                return new GhastEntity(w);
            case "blaze":
                return new BlazeEntity(w);
            case "villager":
                return new VillagerEntity(w);
            case "irongolem":
                return new IronGolemEntity(w);
            case "snowgolem":
                return new SnowGolemEntity(w);
            case "squid":
                return new SquidEntity(w);
            case "bat":
                return new BatEntity(w);
            case "snowball":
                return new SnowballEntity(w, s.x, s.y, s.z);
            case "egg":
                return new EggEntity(w, s.x, s.y, s.z);
            case "pearl":
                return new EnderPearlEntity(w, s.x, s.y, s.z);
            case "xpbottle":
                return new ExperienceBottleEntity(w, s.x, s.y, s.z);
            case "potion":
                return new PotionEntity(w, s.x, s.y, s.z, s.i("potion", 16385));
            case "fireball":
                return new FireballEntity(w, s.x, s.y, s.z, 0.1, 0.0, 0.0);
            case "smallfireball":
                return new SmallFireballEntity(w, s.x, s.y, s.z, 0.1, 0.0, 0.0);
            case "item":
                return new ItemEntity(w, s.x, s.y, s.z, new ItemStack(s.i("id", 1), s.i("count", 1), s.i("dmg", 0)));
            case "xporb":
                return new ExperienceOrbEntity(w, s.x, s.y, s.z, s.i("xp", 1));
            case "arrow":
                return new ArrowEntity(w, s.x, s.y, s.z);
            case "tnt":
                return new PrimedTntEntity(w, s.x, s.y, s.z, null);
            case "boat":
                return new BoatEntity(w, s.x, s.y, s.z);
            case "minecart":
                // variant: 0 rideable, 1 chest, 2 furnace, 3 TNT, 4 spawner, 5 hopper
                return MinecartEntity.create(w, s.x, s.y, s.z, s.i("variant", 0));
            case "fallingblock":
                return new FallingBlockEntity(w, s.x, s.y, s.z, s.i("block", 12), s.i("dmg", 0));
            case "crystal":
                return new EnderCrystalEntity(w, s.x, s.y, s.z);
            case "eye":
                return new EnderEyeEntity(w, s.x, s.y, s.z);
            case "wither":
                return new WitherEntity(w);
            case "witherskull":
                return new WitherSkullEntity(w, s.x, s.y, s.z, 0.1, 0.0, 0.0);
            case "bobber": {
                // thrower=me (the camera's player, default) or thrower=<N> (the player of entity N, made before): the constructor
                // makes the bobber that player's fishingBobber
                String who = s.s("thrower", "me");
                Entity th = who.equals("me") ? SceneEntities.me : SceneEntities.all.get(Integer.parseInt(who) - 1).entity;
                return new FishingBobberEntity(w, s.x, s.y, s.z, (PlayerEntity) th);
            }
            case "knot":
                return new LeadKnotEntity(w, (int) s.x, (int) s.y, (int) s.z);
            case "painting":
                return new PaintingEntity(w, (int) s.x, (int) s.y, (int) s.z, s.i("dir", 2), s.s("motive", "Kebab"));
            case "itemframe": {
                // x y z: the wall block; dir (default 2); id / dmg: the item shown (none without id); rot: its rotation
                ItemFrameEntity f = new ItemFrameEntity(w, (int) s.x, (int) s.y, (int) s.z, s.i("dir", 2));
                if (s.i("id", 0) > 0) {
                    f.setDisplayItem(new ItemStack(s.i("id", 0), 1, s.i("dmg", 0)));
                    f.setItemRotation(s.i("rot", 0));
                }
                return f;
            }
            case "horse":
                return new HorseBaseEntity(w);
            case "player":
                // (a name nobody owns: the skin download fails and the default skin shows)
                return new RemoteClientPlayerEntity(w, s.s("name", "oracle_nobody_01"));
            default:
                throw new IllegalArgumentException("scene entity kind " + s.kind);
        }
    }

    private static final String[] SLOTS = {"held", "boots", "legs", "chest", "helmet"};

    static void pin(SceneEntities.Spec s) {
        Entity e = s.entity;
        if (e instanceof ItemEntity) {
            ItemEntity it = (ItemEntity) e;
            it.age = s.i("age", 0);
            it.bobOffset = s.f("hover", 0.0F);
        } else if (e instanceof ExperienceOrbEntity) {
            ((ExperienceOrbEntity) e).renderTicks = s.i("rt", 0);
        } else if (e instanceof ArrowEntity) {
            ((ArrowEntity) e).shake = s.i("shake", 0);
        } else if (e instanceof PrimedTntEntity) {
            ((PrimedTntEntity) e).fuseTimer = s.i("fuse", 40);
        } else if (e instanceof TntMinecartEntity) {
            // fuseTicks: -1 unprimed (never 0: the client world's tick would explode it)
            SceneEntities.set(e, "fuseTicks", s.i("fuse", -1));
        } else if (e instanceof EnderCrystalEntity) {
            ((EnderCrystalEntity) e).renderTicks = s.i("rt", 0);
        } else if (e instanceof WitherSkullEntity) {
            ((WitherSkullEntity) e).getSyncedData().update(10, Byte.valueOf((byte) (s.b("charged") ? 1 : 0)));
        } else if (e instanceof WitherEntity) {
            WitherEntity wi = (WitherEntity) e;
            wi.setInvulnerabilityTimer(s.i("invul", 0));
            // the side heads have turned to the body (nothing is tracked): the client's ticks left them there
            float body = s.f("body", s.f("yaw", 0.0F));
            float[] yaws = (float[]) SceneEntities.get(wi, "sideHeadYaws");
            float[] prevYaws = (float[]) SceneEntities.get(wi, "prevSideHeadYaws");
            float[] pitches = (float[]) SceneEntities.get(wi, "sideHeadPitches");
            float[] prevPitches = (float[]) SceneEntities.get(wi, "prevSideHeadPitches");
            for (int i = 0; i < 2; i++) {
                yaws[i] = prevYaws[i] = body;
                pitches[i] = prevPitches[i] = 0.0F;
            }
        }
        if (e instanceof PassiveEntity) {
            // the growing age (data 12): negative is a baby
            ((PassiveEntity) e).setBreedingAge(s.i("age", 0));
        }
        if (e instanceof LivingEntity) {
            LivingEntity m = (LivingEntity) e;
            for (int i = 0; i < SLOTS.length; i++) {
                int id = s.i(SLOTS[i], 0);
                ItemStack worn = id > 0 ? new ItemStack(id, 1, s.i(SLOTS[i] + "dmg", 0)) : null;
                if (worn != null && s.i("ench", 0) > 0) {
                    // ench=<level> (EN): every worn / held stack carries Protection <level> (the glint)
                    worn.addEnchantment(net.minecraft.enchantment.Enchantment.PROTECTION, s.i("ench", 0));
                }
                m.setEquipment(i, worn);
            }
        }
        if (e instanceof PigEntity) {
            ((PigEntity) e).setSaddled(s.b("saddled"));
        } else if (e instanceof SheepEntity) {
            SheepEntity sh = (SheepEntity) e;
            sh.setColor(s.i("color", 0));
            sh.setSheared(s.b("sheared"));
            SceneEntities.set(sh, "eatGrassTimer", s.i("eat", 0));
        } else if (e instanceof ChickenEntity) {
            ChickenEntity c = (ChickenEntity) e;
            c.flapProgress = s.f("flap", 0.0F);
            c.lastFlapProgress = s.f("lflap", c.flapProgress);
            c.flapSpeed = s.f("flapspeed", 0.0F);
            c.lastFlapSpeed = s.f("lflapspeed", c.flapSpeed);
        } else if (e instanceof WolfEntity) {
            WolfEntity wf = (WolfEntity) e;
            wf.setTamed(s.b("tamed"));
            wf.setSitting(s.b("sitting"));
            wf.setAngry(s.b("angry"));
            wf.setBegging(s.b("begging"));
            wf.setCollarColor(s.i("collar", 14));
            wf.getSyncedData().update(18, Float.valueOf(s.f("hp", 20.0F)));
            SceneEntities.set(wf, "wet", s.b("wet"));
            SceneEntities.set(wf, "shaking", s.b("shaking"));
            SceneEntities.set(wf, "shakeProgress", s.f("shake", 0.0F));
            SceneEntities.set(wf, "lastShakeProgress", s.f("lshake", s.f("shake", 0.0F)));
            SceneEntities.set(wf, "headRollAngle", s.f("roll", 0.0F));
            SceneEntities.set(wf, "lastHeadRollAngle", s.f("lroll", s.f("roll", 0.0F)));
        } else if (e instanceof OcelotEntity) {
            OcelotEntity oc = (OcelotEntity) e;
            oc.setTamed(s.b("tamed"));
            oc.setSitting(s.b("sitting"));
            oc.setCatVariant(s.i("cat", 0));
            oc.setSneaking(s.b("sneak"));
            oc.setSprinting(s.b("sprint"));
        } else if (e instanceof ZombiePigmanEntity) {
            ((ZombieEntity) e).setBaby(s.b("baby"));
        } else if (e instanceof ZombieEntity) {
            ZombieEntity z = (ZombieEntity) e;
            z.setBaby(s.b("baby"));
            z.setType(s.b("villager"));
            z.getSyncedData().update(14, Byte.valueOf((byte) (s.i("converting", -1) > 0 ? 1 : 0)));
        } else if (e instanceof SkeletonEntity) {
            SkeletonEntity sk = (SkeletonEntity) e;
            if (sk.getType() != s.i("wither", 0)) {
                sk.setType(s.i("wither", 0));
            }
        } else if (e instanceof CreeperEntity) {
            CreeperEntity c = (CreeperEntity) e;
            c.getSyncedData().update(17, Byte.valueOf((byte) (s.b("powered") ? 1 : 0)));
            c.getSyncedData().update(16, Byte.valueOf((byte) 0));
            SceneEntities.set(c, "fuse", s.i("fuse", 0));
            SceneEntities.set(c, "lastFuse", s.i("lfuse", s.i("fuse", 0)));
        } else if (e instanceof MagmaCubeEntity || e instanceof SlimeEntity) {
            SlimeEntity sl = (SlimeEntity) e;
            if (sl.getSize() != s.i("size", 1)) {
                SceneEntities.call(sl, "setSize", Integer.valueOf(s.i("size", 1)));
            }
            sl.stretch = sl.lastStretch = sl.targetStretch = 0.0F;
        } else if (e instanceof EndermanEntity) {
            EndermanEntity en = (EndermanEntity) e;
            en.setCarriedBlock(s.i("block", 0));
            en.setAngry(s.b("angry"));
        } else if (e instanceof GhastEntity) {
            ((GhastEntity) e).getSyncedData().update(16, Byte.valueOf((byte) (s.b("charging") ? 1 : 0)));
            ((GhastEntity) e).lastChargeTicks = ((GhastEntity) e).chargeTicks = 0;
        } else if (e instanceof BlazeEntity) {
            ((BlazeEntity) e).setFireActive(s.b("fire"));
        } else if (e instanceof VillagerEntity) {
            ((VillagerEntity) e).setProfession(s.i("profession", 0));
        } else if (e instanceof IronGolemEntity) {
            SceneEntities.set(e, "attackTicksLeft", s.i("attackticks", 0));
            SceneEntities.set(e, "lookingAtVillagerTicksLeft", s.i("rose", 0));
        } else if (e instanceof SquidEntity) {
            SquidEntity sq = (SquidEntity) e;
            sq.tentacleRotation = s.f("tentacle", 0.0F);
            sq.lastTentacleRotation = s.f("ltentacle", sq.tentacleRotation);
            sq.bodyPitch = s.f("bodypitch", 0.0F);
            sq.lastBodyPitch = s.f("lbodypitch", sq.bodyPitch);
            sq.bodyRoll = s.f("bodyroll", 0.0F);
            sq.lastBodyRoll = s.f("lbodyroll", sq.bodyRoll);
        } else if (e instanceof BatEntity) {
            ((BatEntity) e).setRoosting(s.b("roosting"));
        } else if (e instanceof HorseBaseEntity) {
            HorseBaseEntity h = (HorseBaseEntity) e;
            h.setType(s.i("htype", 0));
            h.setVariant(s.i("variant", 0));
            h.setArmorTier(s.i("armor", 0));
            int flags = s.i("flags", 0);
            for (int bit : new int[] {2, 4, 8, 16, 32, 64, 128}) {
                SceneEntities.call(h, "setHorseFlag", Integer.valueOf(bit), Boolean.valueOf((flags & bit) != 0));
            }
            h.type = s.i("rear", 0);
        } else if (e instanceof PlayerEntity) {
            PlayerEntity p = (PlayerEntity) e;
            p.setSneaking(s.b("sneak"));
            if (s.has("sleep") && !p.isSleeping()) {
                // sleep=<x>:<y>:<z> (P7-9): the player lies in the bed whose head block is there (the client's trySleep: size 0.2, eyeHeight
                // 0.2, the camera offset, sleepingPos); the scene's x y z is where it is drawn
                String[] b = s.s("sleep", "0:0:0").split(":");
                p.trySleep(Integer.parseInt(b[0]), Integer.parseInt(b[1]), Integer.parseInt(b[2]));
                p.setPosition(s.x, s.y, s.z);
            }
            SceneEntities.set(p, "bob", s.f("bob", 0.0F));
            SceneEntities.set(p, "lastBob", s.f("lbob", s.f("bob", 0.0F)));
        }
        if (e instanceof MobEntity && s.has("cname")) {
            ((MobEntity) e).setCustomName(s.s("cname", ""));
        }
        if (e instanceof MobEntity && (s.has("cname") || s.has("cnamevisible"))) {
            ((MobEntity) e).setCustomNameVisibility(s.b("cnamevisible"));
        }
        if (s.has("nid")) {
            e.networkId = s.i("nid", 0);
        }
        if (e instanceof LivingEntity && s.has("stuck")) {
            ((LivingEntity) e).setStuckArrows(s.i("stuck", 0));
        }
        if (e instanceof LivingEntity && s.has("health")) {
            ((LivingEntity) e).setHealth(s.f("health", 1.0F));
        }
    }
}
