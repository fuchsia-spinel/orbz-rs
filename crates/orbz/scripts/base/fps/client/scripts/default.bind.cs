if (isObject(MoveMap))
{
    MoveMap.delete();
}

new ActionMap(MoveMap);

function voiceMessage(%index)
{
    if (!countdownHud.visible)
    {
        commandToServer('voiceMessage', %index);
    }
}

MoveMap.bindCmd(keyboard, 1, "", "voiceMessage(1);");
MoveMap.bindCmd(keyboard, 2, "", "voiceMessage(2);");
MoveMap.bindCmd(keyboard, 3, "", "voiceMessage(3);");
MoveMap.bindCmd(keyboard, 4, "", "voiceMessage(4);");
MoveMap.bindCmd(keyboard, 5, "", "voiceMessage(5);");
MoveMap.bindCmd(keyboard, 6, "", "voiceMessage(6);");
MoveMap.bindCmd(keyboard, 7, "", "voiceMessage(7);");
MoveMap.bindCmd(keyboard, 8, "", "voiceMessage(8);");
MoveMap.bindCmd(keyboard, 9, "", "voiceMessage(9);");
MoveMap.bindCmd(keyboard, 0, "", "voiceMessage(0);");
MoveMap.bindCmd(keyboard, "v", "", "voiceMessage(-1);");

function escapeFromGame()
{
    quitDlg.show();
}

MoveMap.bindCmd(keyboard, "escape", "", "escapeFromGame();");

function enableChatMessage(%val)
{
    if (%val && !$pref::Game::parentalFilter)
    {
        chatInputHud.show();
    }
}

function enableChatMessage1(%val)
{
    enableChatMessage(%val);
}

function enableChatMessage2(%val)
{
    enableChatMessage(%val);
}

function toggleRadarZoom(%val)
{
    if (%val)
    {
        radarCtrl.toggleZoomFactor();
    }
}

function toggleHudWindows(%val)
{
    if (!%val)
    {
        return;
    }
    if (playGui.controlsHidden)
    {
        playGui.skipSpectatorMessage = 1;
        playGui.showControls();
    }
    else
    {
        playGui.hideControls();
    }
}

function toggleScoreBoard(%val)
{
    if (!%val)
    {
        return;
    }
    scoreBoardHud.toggle();
}

function toggleRadar(%val)
{
    if (!%val)
    {
        return;
    }
    radarHud.toggle();
}

function nextCrosshair(%val)
{
    if (!%val)
    {
        return;
    }
    crossHairHud.next();
}

MoveMap.bind(keyboard, r, toggleRadarZoom);
MoveMap.bind(keyboard, F2, toggleScoreBoard);
MoveMap.bind(keyboard, F3, toggleRadar);
MoveMap.bind(keyboard, backslash, enableChatMessage1);
MoveMap.bind(keyboard, enter, enableChatMessage2);
MoveMap.bind(keyboard, F9, toggleHudWindows);
MoveMap.bind(keyboard, c, nextCrosshair);
$movementSpeed = 1;

function setSpeed(%speed)
{
    if (%speed)
    {
        $movementSpeed = %speed;
    }
}

function moveleft(%val)
{
    if ($Client::isSpectating)
    {
        $mvLeftAction = %val;
    }
}

function moveright(%val)
{
    if ($Client::isSpectating)
    {
        $mvRightAction = %val;
    }
}

function moveForward(%val)
{
    if ($Client::isSpectating)
    {
        $mvForwardAction = %val;
    }
}

function movebackward(%val)
{
    if ($Client::isSpectating)
    {
        $mvBackwardAction = %val;
    }
}

function moveup(%val)
{
    $mvUpAction = %val;
}

function movedown(%val)
{
    $mvDownAction = %val;
}

function turnLeft(%val)
{
    $mvYawRightSpeed = %val ? $pref::Input::KeyboardTurnSpeed : 0;
}

function turnRight(%val)
{
    $mvYawLeftSpeed = %val ? $pref::Input::KeyboardTurnSpeed : 0;
}

function panUp(%val)
{
    $mvPitchDownSpeed = %val ? $pref::Input::KeyboardTurnSpeed : 0;
}

function panDown(%val)
{
    $mvPitchUpSpeed = %val ? $pref::Input::KeyboardTurnSpeed : 0;
}

function getMouseAdjustAmount(%val)
{
    if ($pref::Input::MouseSensitivity == 1)
    {
        %ms = 0.0005;
    }
    else if ($pref::Input::MouseSensitivity == 2)
    {
        %ms = 0.002;
    }
    else if ($pref::Input::MouseSensitivity == 3)
    {
        %ms = 0.004;
    }
    else if ($pref::Input::MouseSensitivity == 4)
    {
        %ms = 0.007;
    }
    else if ($pref::Input::MouseSensitivity == 5)
    {
        %ms = 0.01;
    }
    else
    {
        %ms = $pref::Input::MouseSensitivity;
    }
    %ret = %val * ($cameraFov / 90) * %ms;
    return %ret;
}

function yaw(%val)
{
    $mvYaw += getMouseAdjustAmount(%val);
}

function pitch(%val)
{
    %invert = 1;
    if ($pref::Controls::invertMouse == 1)
    {
        %invert = -1;
    }
    $mvPitch += %invert * getMouseAdjustAmount(%val);
}

function jump(%val)
{
    $mvTriggerCount2++;
}

MoveMap.bind(keyboard, a, moveleft);
MoveMap.bind(keyboard, d, moveright);
MoveMap.bind(keyboard, w, moveForward);
MoveMap.bind(keyboard, s, movebackward);
MoveMap.bind(mouse, xaxis, yaw);
MoveMap.bind(mouse, yaxis, pitch);

function mouseFire(%val)
{
    $mvTriggerCount0++;
}

function altTrigger(%val)
{
    $mvTriggerCount1++;
}

function onRightClick2(%val)
{
    onRightClick(%val);
}

MoveMap.bind(mouse, button0, onLeftClick);
MoveMap.bind(mouse, button1, onRightClick);
MoveMap.bind(keyboard, space, onRightClick2);

if ($Pref::player::CurrentFOV $= "")
{
    $Pref::player::CurrentFOV = 45;
}

function setZoomFOV(%val)
{
    if (%val)
    {
        toggleZoomFOV();
    }
}

function toggleZoom(%val)
{
    if (%val)
    {
        $ZoomOn = 1;
        setFov($Pref::player::CurrentFOV);
    }
    else
    {
        $ZoomOn = 0;
        setFov($pref::Player::defaultFov);
    }
}

function startRecordingDemo(%val)
{
    if (%val)
    {
        startDemoRecord();
    }
}

function stopRecordingDemo(%val)
{
    if (%val)
    {
        stopDemoRecord();
    }
}

function dropCameraAtPlayer(%val)
{
    if (%val)
    {
        commandToServer('dropCameraAtPlayer');
    }
}

function dropPlayerAtCamera(%val)
{
    if (%val)
    {
        commandToServer('DropPlayerAtCamera');
    }
}

MoveMap.bind(keyboard, left, leftBallSpin);
MoveMap.bind(keyboard, right, rightBallSpin);
$MFDebugRenderMode = 0;

function cycleDebugRenderMode(%val)
{
    if (!%val)
    {
        return;
    }
    if ($MFDebugRenderMode == 0)
    {
        $MFDebugRenderMode = 1;
        GLEnableOutline(1);
    }
    else if ($MFDebugRenderMode == 1)
    {
        $MFDebugRenderMode = 2;
        GLEnableOutline(0);
        setInteriorRenderMode(7);
        showInterior();
    }
    else if ($MFDebugRenderMode == 2)
    {
        $MFDebugRenderMode = 0;
        setInteriorRenderMode(0);
        GLEnableOutline(0);
        show();
    }
}

$saveProfileLogMode = 0;

function doProfile(%val)
{
    if (%val)
    {
        echo("Starting profile session...");
        $saveProfileLogMode = getLogMode();
        setLogMode(0);
        profilerDump();
        profilerEnable(1);
    }
    else
    {
        echo("Ending profile session...");
        if ($saveProfileLogMode)
        {
            setLogMode(1);
        }
        profilerDump();
        profilerEnable(0);
    }
}

GlobalActionMap.bind(keyboard, "ctrl tilde", toggleConsole);
GlobalActionMap.bindCmd(keyboard, "alt enter", "", "altEnterToggleFullScreen();");
GlobalActionMap.bindCmd(keyboard, "F1", "", "helpDlg.toggle();");
GlobalActionMap.bind(keyboard, "ctrl F3", doProfile);
