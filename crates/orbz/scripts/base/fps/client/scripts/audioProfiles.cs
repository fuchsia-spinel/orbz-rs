$DefaultAudioType = 0;
$GuiAudioType = 1;
$SimAudioType = 2;
$MusicAudioType = 3;
$VoiceAudioType = 4;

new AudioDescription(AudioDefault)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $DefaultAudioType;
};

new AudioDescription(AudioGui)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $GuiAudioType;
};

new AudioDescription(AudioSim)
{
    volume = "1";
    isLooping = "1";
    is3D = "1";
    type = $SimAudioType;
};

new AudioDescription(AudioMusic)
{
    volume = "1";
    isLooping = "1";
    isStreaming = "1";
    is3D = "0";
    type = $MusicAudioType;
};

new AudioDescription(EnvironmentAudio)
{
    volume = "1";
    isLooping = "1";
    is3D = "1";
    type = $SimAudioType;
    referenceDistance = "20";
    maxDistance = "1000";
    environmentLevel = "1";
};

new AudioDescription(PowerupAudio)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $SimAudioType;
};

new AudioDescription(PowerupLoopingAudio)
{
    volume = "1";
    isLooping = "1";
    is3D = "0";
    type = $SimAudioType;
};

new AudioDescription(UnderWaterAudio)
{
    volume = "1";
    isLooping = "1";
    is3D = "0";
    type = $SimAudioType;
};

new AudioDescription(CountdownAudio)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $SimAudioType;
};

new AudioDescription(RoundCompleteAudio)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $SimAudioType;
};

new AudioDescription(voiceMessageAudio)
{
    volume = "1";
    isLooping = "0";
    is3D = "0";
    type = $VoiceAudioType;
};

new AudioProfile(MenuMusic)
{
    fileName = "~/data/sound/music.ogg";
    description = "AudioMusic";
    preload = "1";
};

new AudioProfile(GameMusic)
{
    fileName = "~/data/sound/orbz2.ogg";
    description = "AudioMusic";
    preload = "1";
};

new AudioProfile(buttonDownAudioProfile)
{
    fileName = "~/data/sound/buttonDown.ogg";
    description = "AudioGui";
    preload = "1";
};

new AudioProfile(optionButtonDownAudioProfile)
{
    fileName = "~/data/sound/optionButtonDown.ogg";
    description = "AudioGui";
    preload = "1";
};

new AudioProfile(freezeFrameAudioProfile)
{
    fileName = "~/data/sound/usefreez.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(gooberAudioProfile)
{
    fileName = "~/data/sound/usegoob.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(demagAudioProfile)
{
    fileName = "~/data/sound/usedemag.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(floaterAudioProfile)
{
    fileName = "~/data/sound/usefloat.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(moneyShotAudioProfile)
{
    fileName = "~/data/sound/usemoney.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(stickyShotAudioProfile)
{
    fileName = "~/data/sound/usestick.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(superShotAudioProfile)
{
    fileName = "~/data/sound/usesuper.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(teleporterAudioProfile)
{
    fileName = "~/data/sound/usetele.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(globalGooberAudioProfile)
{
    fileName = "~/data/sound/globalGoober.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(globalFreezeFrameAudioProfile)
{
    fileName = "~/data/sound/globalFreezeFrame.ogg";
    description = "PowerupLoopingAudio";
    preload = "0";
};

new AudioProfile(globalTeleporterAudioProfile)
{
    fileName = "~/data/sound/globalTeleporter.ogg";
    description = "PowerupAudio";
    preload = "0";
};

new AudioProfile(voiceAudioProfile0)
{
    fileName = "~/data/sound/voice/vox13.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile1)
{
    fileName = "~/data/sound/voice/vox14.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile2)
{
    fileName = "~/data/sound/voice/vox07.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile3)
{
    fileName = "~/data/sound/voice/vox12.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile4)
{
    fileName = "~/data/sound/voice/vox05.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile5)
{
    fileName = "~/data/sound/voice/vox11.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile6)
{
    fileName = "~/data/sound/voice/vox01.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile7)
{
    fileName = "~/data/sound/voice/vox02.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile8)
{
    fileName = "~/data/sound/voice/vox09.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile9)
{
    fileName = "~/data/sound/voice/vox10.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile10)
{
    fileName = "~/data/sound/voice/vox08.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile11)
{
    fileName = "~/data/sound/voice/vox20.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile12)
{
    fileName = "~/data/sound/voice/vox22.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile13)
{
    fileName = "~/data/sound/voice/vox17.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile14)
{
    fileName = "~/data/sound/voice/vox18.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(voiceAudioProfile15)
{
    fileName = "~/data/sound/voice/vox19.ogg";
    description = "voiceMessageAudio";
    preload = "1";
};

new AudioProfile(endRoundAudioProfile)
{
    fileName = "~/data/sound/endRound.ogg";
    description = "RoundCompleteAudio";
    preload = "1";
};

new AudioProfile(underWaterAudioProfile)
{
    fileName = "~/data/sound/underWater.ogg";
    description = "UnderWaterAudio";
    preload = "1";
};

new AudioProfile(countdown1AudioProfile)
{
    fileName = "~/data/sound/countdown1.ogg";
    description = "CountdownAudio";
    preload = "1";
};

new AudioProfile(countdown2AudioProfile)
{
    fileName = "~/data/sound/countdown2.ogg";
    description = "CountdownAudio";
    preload = "1";
};

new AudioProfile(countdown3AudioProfile)
{
    fileName = "~/data/sound/countdown3.ogg";
    description = "CountdownAudio";
    preload = "1";
};

new AudioProfile(countdownGoAudioProfile)
{
    fileName = "~/data/sound/countdownGo.ogg";
    description = "CountdownAudio";
    preload = "1";
};
