function buildPerfFileList()
{
    $nbrPerfFiles = 0;
    %filespec = "fps/recordings/*.tst";
    for (%file = findFirstFile(%filespec); %file !$= ""; %file = findNextFile(%filespec))
    {
        if (strstr(%file, "/CVS/") == -1)
        {
            $perfFiles[$nbrPerfFiles] = %file;
            $nbrPerfFiles++;
        }
    }
}

function startPerformanceTest()
{
    buildPerfFileList();
    if ($nbrPerfFiles == 0)
    {
        error("No recordings to test performance with!");
        quit();
        return;
    }
    demoPlaybackMap.push();
    $perfStart::displayDevice = $pref::Video::displayDevice;
    $perfStart::resolution = $pref::Video::resolution;
    $perfStart::fullScreen = $pref::Video::fullScreen;
    $perfStart::VisibleDistanceMod = $pref::visibleDistanceMod;
    $perfStart::terrainDetail = $pref::Terrain::screenError;
    $perfStart::shapeDetail = $pref::TS::screenError;
    $perfStart::interiorDetail = $pref::Interior::detailAdjust;
    $perfStart::CloudsOn = $pref::CloudsOn;
    $perfStart::NumCloudLayers = $pref::NumCloudLayers;
    $perfStart::particleDetail = $pref::Particle::detailAdjust;
    $perfStart::disableVerticalSync = $pref::Video::disableVerticalSync;
    $nbrPerfRes = 6;
    $curPerfRes = 0;
    perfSetRes();
    $curPerfFile = 0;
    startDemoPlayback($perfFiles[$curPerfFile]);
}

function perfSetRes()
{
    $pref::Video::disableVerticalSync = 1;
    if ($curPerfRes == 0)
    {
        setDisplayDevice($pref::Video::displayDevice, 1024, 768, 32, 1);
        qualityPresetHighButton.onAction();
    }
    else if ($curPerfRes == 1)
    {
        setDisplayDevice($pref::Video::displayDevice, 1024, 768, 32, 1);
        qualityPresetMediumButton.onAction();
    }
    else if ($curPerfRes == 2)
    {
        setDisplayDevice($pref::Video::displayDevice, 1024, 768, 32, 1);
        qualityPresetLowButton.onAction();
    }
    else if ($curPerfRes == 3)
    {
        setDisplayDevice($pref::Video::displayDevice, 1024, 768, 16, 1);
        qualityPresetHighButton.onAction();
    }
    else if ($curPerfRes == 4)
    {
        setDisplayDevice($pref::Video::displayDevice, 800, 600, 32, 1);
        qualityPresetHighButton.onAction();
    }
    else if ($curPerfRes == 5)
    {
        setDisplayDevice($pref::Video::displayDevice, 800, 600, 16, 1);
        qualityPresetLowButton.onAction();
    }
}

function perfFilePlaybackComplete()
{
    $curPerfRes++;
    if ($curPerfRes > $nbrPerfRes)
    {
        $curPerfRes = 0;
        $curPerfFile++;
        if ($curPerfFile > $nbrPerfFiles - 1)
        {
            perfTestCancelled();
            return;
        }
    }
    perfSetRes();
    disconnect();
    startDemoPlayback($perfFiles[$curPerfFile]);
}

function perfTestCancelled()
{
    setDisplayDevice($perfStart::displayDevice, getWord($perfStart::resolution, 0), getWord($perfStart::resolution, 1), getWord($perfStart::resolution, 2), $perfStart::fullScreen);
    $pref::visibleDistanceMod = $perfStart::VisibleDistanceMod;
    $pref::Terrain::screenError = $perfStart::terrainDetail;
    $pref::TS::screenError = $perfStart::shapeDetail;
    $pref::Interior::detailAdjust = $perfStart::interiorDetail;
    $pref::CloudsOn = $perfStart::CloudsOn;
    $pref::NumCloudLayers = $perfStart::NumCloudLayers;
    $pref::Particle::detailAdjust = $perfStart::particleDetail;
    $pref::Video::disableVerticalSync = $perfStart::disableVerticalSync;
    quit();
}
