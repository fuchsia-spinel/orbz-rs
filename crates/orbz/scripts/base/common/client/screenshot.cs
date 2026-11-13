function formatImageNumber(%number)
{
    if (%number < 10)
    {
        %number = 0 @ %number;
    }
    if (%number < 100)
    {
        %number = 0 @ %number;
    }
    if (%number < 1000)
    {
        %number = 0 @ %number;
    }
    if (%number < 10000)
    {
        %number = 0 @ %number;
    }
    return %number;
}

function recordMovie(%movieName, %fps)
{
    $timeAdvance = 1000 / %fps;
    $screenGrabThread = schedule("movieGrabScreen(" @ %movieName @ ", 0);", $timeAdvance);
}

function movieGrabScreen(%movieName, %frameNumber)
{
    screenShot(%movieName @ formatImageNumber(%frameNumber) @ ".png");
    $screenGrabThread = schedule("movieGrabScreen(" @ %movieName @ "," @ %frameNumber + 1 @ ");", $timeAdvance);
}

function stopMovie()
{
    cancel($screenGrabThread);
}

$screenshotNumber = 0;

function doScreenShot(%val)
{
    if (%val)
    {
        if ($pref::Video::nextScreenShotNumber $= "")
        {
            $pref::Video::nextScreenShotNumber = 0;
        }
        $pref::interior::showdetailmaps = 0;
        screenShot("screenshot_" @ formatImageNumber($pref::Video::nextScreenShotNumber++) @ ".png");
    }
}

GlobalActionMap.bind(keyboard, "ctrl p", doScreenShot);
