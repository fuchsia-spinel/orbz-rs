function OpenALInit()
{
    OpenALShutdownDriver();
    echo("");
    echo("OpenAL Driver Init:");
    echo($pref::Audio::driver);
    if ($pref::Audio::driver $= "OpenAL")
    {
        if (!OpenALInitDriver())
        {
            error("   Failed to initialize driver.");
            $Audio::initFailed = 1;
        }
    }
    echo("   Vendor: " @ alGetString("AL_VENDOR"));
    echo("   Version: " @ alGetString("AL_VERSION"));
    echo("   Renderer: " @ alGetString("AL_RENDERER"));
    echo("   Extensions: " @ alGetString("AL_EXTENSIONS"));
    alxListenerf(AL_GAIN_LINEAR, $pref::Audio::masterVolume);
    for (%channel = 1; %channel <= 8; %channel++)
    {
        alxSetChannelVolume(%channel, adjustChannelVolume($pref::Audio::channelVolume[%channel]));
    }
    echo("");
}

function OpenALShutdown()
{
    OpenALShutdownDriver();
}

$musicFadeVolume = 0;
$musicHandle = 0;
$musicTrack = "";
$musicFadeTimer = 0;

function isTrackPlaying(%track)
{
    return %track $= $musicTrack;
}

function startMusic(%track)
{
    $lastMusicTrack = %track;
    cancel($musicFadeTimer);
    if ($musicTrack $= %track)
    {
        return;
    }
    alxStop($musicHandle);
    alxSetChannelVolume($MusicAudioType, adjustChannelVolume($pref::Audio::channelVolume[$MusicAudioType]));
    if ($pref::Audio::channelVolume[$MusicAudioType] != 0 && $pref::Audio::masterVolume != 0)
    {
        $musicHandle = alxPlay(%track);
        $musicTrack = %track;
    }
}

function stopMusic()
{
    alxStop($musicHandle);
    $musicTrack = "";
}

function fadeMusic()
{
    $musicFadeVolume = alxGetChannelVolume($MusicAudioType);
    $musicFadeTimer = schedule(100, 0, fadeMusicSchedule);
}

function fadeMusicSchedule()
{
    $musicFadeVolume -= 0.1;
    if ($musicFadeVolume < 0)
    {
        alxStop($musicHandle);
        $musicTrack = "";
        return;
    }
    alxSetChannelVolume($MusicAudioType, adjustChannelVolume($musicFadeVolume));
    $musicFadeTimer = schedule(50, 0, fadeMusicSchedule);
}

function adjustChannelVolume(%volume)
{
    if (%volume == 0.25)
    {
        %actual = 0.6;
    }
    else if (%volume == 0.5)
    {
        %actual = 0.84;
    }
    else if (%volume == 0.75)
    {
        %actual = 0.925;
    }
    else
    {
        %actual = %volume;
    }
    return %actual;
}
