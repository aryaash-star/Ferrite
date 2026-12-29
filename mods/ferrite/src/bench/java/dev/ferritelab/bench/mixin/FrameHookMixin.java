package dev.ferritelab.bench.mixin;

import dev.ferritelab.bench.VanillaBench;

import net.minecraft.client.Minecraft;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(Minecraft.class)
public abstract class FrameHookMixin {
    @Inject(method = "runTick", at = @At("HEAD"))
    private void ferriteBenchFrame(boolean advanceGameTime, CallbackInfo callback) {
        VanillaBench.frame((Minecraft) (Object) this);
    }
}
