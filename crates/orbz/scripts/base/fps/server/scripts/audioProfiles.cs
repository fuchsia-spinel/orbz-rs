datablock AudioDescription(AudioFar3d)
{
    volume = "1";
    isLooping = "0";
    is3D = "1";
    referenceDistance = "200";
    maxDistance = "1000";
    type = $SimAudioType;
};

datablock AudioDescription(AudioDefault3d)
{
    volume = "1";
    isLooping = "0";
    is3D = "1";
    referenceDistance = "20";
    maxDistance = "100";
    type = $SimAudioType;
};

datablock AudioDescription(AudioClose3d)
{
    volume = "1";
    isLooping = "0";
    is3D = "1";
    referenceDistance = "10";
    maxDistance = "60";
    type = $SimAudioType;
};

datablock AudioDescription(AudioClosest3d)
{
    volume = "1";
    isLooping = "0";
    is3D = "1";
    referenceDistance = "5";
    maxDistance = "30";
    type = $SimAudioType;
};

datablock AudioDescription(AudioFarLooping3d)
{
    volume = "1";
    isLooping = "1";
    is3D = "1";
    referenceDistance = "60";
    maxDistance = "200";
    type = $SimAudioType;
};

datablock AudioDescription(AudioDefaultLooping3d)
{
    volume = "1";
    isLooping = "1";
    is3D = "1";
    referenceDistance = "20";
    maxDistance = "100";
    type = $SimAudioType;
};

datablock AudioDescription(AudioCloseLooping3d)
{
    volume = "1";
    isLooping = "1";
    is3D = "1";
    referenceDistance = "10";
    maxDistance = "50";
    type = $SimAudioType;
};

datablock AudioDescription(AudioClosestLooping3d)
{
    volume = "1";
    isLooping = "1";
    is3D = "1";
    referenceDistance = "5";
    maxDistance = "30";
    type = $SimAudioType;
};

datablock AudioDescription(Audio2D)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $SimAudioType;
};

datablock AudioDescription(AudioLooping2D)
{
    volume = "1";
    isLooping = "1";
    is3D = "0";
    type = $SimAudioType;
};

datablock AudioDescription(AudioMusic)
{
    volume = "1";
    isLooping = "1";
    isStreaming = "1";
    is3D = "0";
    type = $DefaultAudioType;
};

datablock AudioDescription(AudioSoftBounce)
{
    volume = "0.6";
    isLooping = "0";
    is3D = "1";
    referenceDistance = "10";
    maxDistance = "60";
    type = $SimAudioType;
};

datablock AudioDescription(AudioHardBounce)
{
    volume = "0.9";
    isLooping = "0";
    is3D = "1";
    referenceDistance = "10";
    maxDistance = "60";
    type = $SimAudioType;
};

datablock AudioProfile(shootBallSlowAudioProfile)
{
    fileName = "~/data/sound/shootBallSlow.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(shootBallMedAudioProfile)
{
    fileName = "~/data/sound/shootBallMed.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(shootBallFastAudioProfile)
{
    fileName = "~/data/sound/shootBallFast.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(shootSubmergedBallAudioProfile)
{
    fileName = "~/data/sound/shootSubmergedBall.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(acceleratorAudioProfile)
{
    fileName = "~/data/sound/accelerator.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(teleportalInAudioProfile)
{
    fileName = "~/data/sound/teleportalIn.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(teleportalOutAudioProfile)
{
    fileName = "~/data/sound/teleportalOut.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(waterInAudioProfile)
{
    fileName = "~/data/sound/waterIn.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(waterOutAudioProfile)
{
    fileName = "~/data/sound/waterOut.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(waterInSoftAudioProfile)
{
    fileName = "~/data/sound/waterInSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(waterOutSoftAudioProfile)
{
    fileName = "~/data/sound/waterOutSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(scoreAudioProfile)
{
    fileName = "~/data/sound/score.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bonusAppearAudioProfile)
{
    fileName = "~/data/sound/bonusAppear.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(powerupAudioProfile)
{
    fileName = "~/data/sound/powerup.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(thunderCrash1)
{
    fileName = "~/data/sound/environment/thunder01.ogg";
    description = AudioFar3d;
    preload = "1";
};

datablock AudioProfile(thunderCrash2)
{
    fileName = "~/data/sound/environment/thunder02.ogg";
    description = AudioFar3d;
    preload = "1";
};

datablock AudioProfile(thunderCrash3)
{
    fileName = "~/data/sound/environment/thunder01.ogg";
    description = AudioFar3d;
    preload = "1";
};

datablock AudioProfile(thunderCrash4)
{
    fileName = "~/data/sound/environment/thunder02.ogg";
    description = AudioFar3d;
    preload = "1";
};

datablock AudioProfile(LightningHitSound)
{
    fileName = "~/data/sound/environment/lightning01.ogg";
    description = AudioFar3d;
    preload = "1";
};

datablock LightningData(DefaultStorm)
{
    strikeTextures[0] = "~/data/fx/lightning/lightning.dml";
    strikeSound = LightningHitSound;
    thunderSounds[0] = thunderCrash1;
    thunderSounds[1] = thunderCrash2;
    thunderSounds[2] = thunderCrash3;
    thunderSounds[3] = thunderCrash4;
    thunderSounds[4] = thunderCrash1;
    thunderSounds[5] = thunderCrash2;
    thunderSounds[6] = thunderCrash3;
    thunderSounds[7] = thunderCrash4;
};

datablock AudioProfile(bounceSoftAudioProfile0)
{
    fileName = "~/data/sound/bounceGrassSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile0)
{
    fileName = "~/data/sound/bounceGrassHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile1)
{
    fileName = "~/data/sound/bounceDirtSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile1)
{
    fileName = "~/data/sound/bounceDirtHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile2)
{
    fileName = "~/data/sound/bounceSandSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile2)
{
    fileName = "~/data/sound/bounceSandHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile3)
{
    fileName = "~/data/sound/bounceStoneSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile3)
{
    fileName = "~/data/sound/bounceStoneHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile4)
{
    fileName = "~/data/sound/bounceSnowSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile4)
{
    fileName = "~/data/sound/bounceSnowHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile5)
{
    fileName = "~/data/sound/bounceIceSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile5)
{
    fileName = "~/data/sound/bounceIceHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile6)
{
    fileName = "~/data/sound/bounceMetalSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile6)
{
    fileName = "~/data/sound/bounceMetalHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceSoftAudioProfile7)
{
    fileName = "~/data/sound/bounceMudSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceHardAudioProfile7)
{
    fileName = "~/data/sound/bounceMudHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceUnderWaterSoftAudioProfile)
{
    fileName = "~/data/sound/bounceUnderWaterSoft.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceUnderWaterHardAudioProfile)
{
    fileName = "~/data/sound/bounceUnderWaterHard.ogg";
    description = "AudioDefault3d";
    preload = "1";
};

datablock AudioProfile(bounceStickyAudioProfile)
{
    fileName = "~/data/sound/bounceSticky.ogg";
    description = "AudioDefault3d";
    preload = "1";
};
