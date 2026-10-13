package screens;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.passive.animal.ChickenEntity;
import net.minecraft.entity.living.mob.passive.animal.CowEntity;
import net.minecraft.entity.living.mob.passive.animal.MooshroomEntity;
import net.minecraft.entity.living.mob.passive.animal.PigEntity;
import net.minecraft.entity.living.mob.passive.animal.SheepEntity;
import net.minecraft.entity.living.mob.passive.PassiveEntity;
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
            default:
                throw new IllegalArgumentException("scene entity kind " + s.kind);
        }
    }

    static void pin(SceneEntities.Spec s) {
        Entity e = s.entity;
        if (e instanceof PassiveEntity) {
            // the growing age (data 12): negative is a baby
            ((PassiveEntity) e).setBreedingAge(s.i("age", 0));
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
            c.flapProgress = c.lastFlapProgress = s.f("flap", 0.0F);
            c.flapSpeed = c.lastFlapSpeed = s.f("flapspeed", 0.0F);
        }
    }
}
