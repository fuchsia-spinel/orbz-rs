function onLeftClick(%val)
{
    if (%val == 0)
    {
        return;
    }
    if (!crossHairHud.visible)
    {
        return;
    }
    if (powerBarHud.visible)
    {
        if (isDemoRecording())
        {
            commandToServer('startShootBall');
        }
        shootBall();
    }
    else
    {
        if (isDemoRecording())
        {
            commandToServer('startPowerMeter');
        }
        startShot();
    }
}

function onRightClick(%val)
{
    if (%val)
    {
        if ($Client::tutorialMode)
        {
            tutorialActivatePowerup();
        }
        usePowerup();
    }
}

$clearShotPowerSchedule = -1;
$ballSpin = 0;
$ballSpinInc = 0;
$ballSpinSchedule = 0;

function startShot()
{
    if ($Client::tutorialMode)
    {
        setTutorialStep(1);
    }
    powerBarCtrl.rewind();
    powerBarHud.visible = 1;
    powerBarCtrl.play();
}

function shootBall()
{
    if ($Client::tutorialMode)
    {
        setTutorialStep(2);
    }
    powerBarCtrl.stop();
    %frame = powerBarCtrl.getFrame();
    %totalFrames = powerBarCtrl.getTotalFrames() - 4;
    %power = (%frame + 1) / %totalFrames * 100;
    if (%power > 100)
    {
        %power = 100;
    }
    if (%power < 20)
    {
        %power = 20;
    }
    commandToServer('shootBall', %power);
    $clearShotPowerSchedule = schedule(500, 0, "clearShotPower");
}

function usePowerup()
{
    commandToServer('usePowerup');
}

function clearShotPower()
{
    powerBarHud.visible = 0;
    $clearShotPowerSchedule = -1;
}

function adjustBallSpin()
{
    $ballSpin += $ballSpinInc;
    if ($ballSpin > 10)
    {
        $ballSpin = 10;
    }
    if ($ballSpin < -10)
    {
        $ballSpin = -10;
    }
    $ballSpinSchedule = schedule(100, 0, "adjustBallSpin");
}

function leftBallSpin(%val)
{
    if (%val)
    {
        $ballSpinInc--;
        adjustBallSpin();
    }
    else
    {
        $ballSpinInc++;
        cancel($ballSpinSchedule);
    }
}

function rightBallSpin(%val)
{
    if (%val)
    {
        $ballSpinInc++;
        adjustBallSpin();
    }
    else
    {
        $ballSpinInc--;
        cancel($ballSpinSchedule);
    }
}

function clientCmdAimFrom()
{
    $Client::aiming = 1;
    if (!playGui.controlsHidden)
    {
        crossHairHud.visible = 1;
    }
}

function clientCmdAttachCameraToBall()
{
    $Client::aiming = 0;
    crossHairHud.visible = 0;
    if ($clearShotPowerSchedule == -1)
    {
        powerBarHud.visible = 0;
    }
}

function clientCmdShowMainMenu()
{
    Canvas.getContent().hide();
    mainMenuGui.schedule(600, show);
}

function clientCmdShowLobby(%retailServer)
{
    if (%retailServer $= "")
    {
        lobbyGui.retailServer = 1;
    }
    else
    {
        lobbyGui.retailServer = %retailServer;
    }
    cancel(loadingGui.returnShow);
    loadingGui.hide();
    lobbyGui.schedule(400, show);
}

function clientCmdStartShootBall()
{
    if (isDemoPlaying())
    {
        shootBall();
    }
}

function clientCmdStartPowerMeter()
{
    if (isDemoPlaying())
    {
        startShot();
    }
}

function clientCmdStartChallenge(%challenge, %desc, %tip, %highScore, %bronze, %silver, %gold)
{
    $Client::challenge = %challenge;
    $Client::challengeDesc = %desc;
    $Client::challengeTip = %tip;
    $Client::challengeHighScore = %highScore;
    $Client::challengeBronze = %bronze;
    $Client::challengeSilver = %silver;
    $Client::challengeGold = %gold;
}

function clientCmdRecordChallenge(%challenge, %unlockedNext, %newHighScore, %medalAwarded, %message)
{
    $Client::challenge = %challenge;
    $Challenge::unlockedNext = %unlockedNext;
    $Challenge::newHighScore = %newHighScore;
    $Challenge::medalAwarded = %medalAwarded;
    $Challenge::message = %message;
}

function clientCmdLeaveMissionArea()
{
    if ($pref::Game::outOfBounds)
    {
        gameTipsHud.showLeaveMissionArea();
        radarCtrl.maxZoomFactor();
    }
}

function clientCmdEnterMissionArea()
{
    gameTipsHud.hide(1);
    radarCtrl.resetZoomFactor();
}
