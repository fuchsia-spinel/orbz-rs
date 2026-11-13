function initTutorial()
{
    $tutorialStarted = 0;
    %group = nameToID("MissionGroup/targets");
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %group.getObject(%i).hide(1);
    }
    %group = nameToID("MissionGroup/powerups");
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %group.getObject(%i).hide(1);
    }
    %group = nameToID("MissionGroup/accelerators");
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %group.getObject(%i).hide(1);
    }
    %group = nameToID("MissionGroup/teleportals");
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %group.getObject(%i).hide(1);
    }
}

function startTutorial()
{
    $tutorialStarted = 1;
    $tutorialStep = -1;
    playGuiTutorialText.setVisible(1);
    playGuiTutorialText.setAlpha(0);
    playGuiTutorialText2.setVisible(1);
    playGuiTutorialText2.setAlpha(0);
    schedule(1000, 0, setTutorialStep, 0);
}

function endTutorial()
{
    $tutorialStarted = 0;
    playGuiTutorialText.setText("");
}

function setTutorialStep(%step)
{
    if (!$tutorialStarted)
    {
        return;
    }
    if (%step != $tutorialStep + 1)
    {
        return;
    }
    $tutorialTargetHit = 0;
    $tutorialPowerupHit = 0;
    $tutorialAccleratorHit = 0;
    $tutorialTeleportalHit = 0;
    $tutorialActivatePowerup = 0;
    %text = "";
    %text2 = "";
    if (%step == 0)
    {
        %text = "Move the mouse to aim and left-click to start your shot.";
    }
    else if (%step == 1)
    {
        %text = "Left-click again to select your shot strength.";
        %text2 = "(The more red in the power bar the farther your shot will go)";
    }
    else if (%step == 2)
    {
        %text = "Move the mouse to look around until your Orb comes to rest.";
    }
    else if (%step == 3)
    {
        %text = "Find and hit the yellow star worth 100 points.";
        %text2 = "(Use the radar in the upper right to help locate the star)";
        tutorialTarget1.hide(0);
        tutorialTarget1.startFade(300, 0, 0);
    }
    else if (%step == 4)
    {
        %text = "Find and hit another yellow star.";
        %text2 = "(If you hit this star without missing, you will recieve a 25 point bonus)";
        tutorialTarget2.hide(0);
        tutorialTarget2.startFade(300, 0, 0);
    }
    else if (%step == 5)
    {
        %text = "Find and hit the orange star worth 200 points.";
        %text2 = "(Aim slightly above the target to account for gravity)";
        tutorialTarget3.hide(0);
        tutorialTarget3.startFade(300, 0, 0);
    }
    else if (%step == 6)
    {
        %text = "Find and hit the red star worth 300 points.";
        %text2 = "(If you hit a star from far away, you will recieve bonus points)";
        tutorialTarget4.hide(0);
        tutorialTarget4.startFade(300, 0, 0);
    }
    else if (%step == 7)
    {
        %text = "Find and hit the power-up to gain special abilities.";
        %text2 = "(The power-up is a rotating blue box with a symbol on it)";
        tutorialSpawnPowerup(tutorialPowerup1);
    }
    else if (%step == 8)
    {
        %text = "Right-click or press the Space Bar to activate your stored power-up.";
        %text2 = "(Your stored power-up is shown as a symbol next to your score)";
    }
    else if (%step == 9)
    {
        %text = "Hit any star with the 'Money Shot' active and score double points.";
        %text2 = "(Note how the power-up symbol next to your score is flashing when activated)";
        tutorialTarget5.hide(0);
        tutorialTarget5.startFade(300, 0, 0);
    }
    else if (%step == 10)
    {
        %text = "Hit the nearby Accelerator to zoom up to the platform.";
        %text2 = "(The Accelerator is a large blue sphere with two arrows inside)";
        tutorialAccelerator.hide(0);
        tutorialAccelerator.startFade(300, 0, 0);
        tutorialSpawnPowerup(tutorialPowerup2);
    }
    else if (%step == 11)
    {
        %text = "Hit the nearby Teleporter to get down off the platform.";
        %text2 = "(The Teleporter is a large blue sphere with three arrows inside)";
        tutorialAccelerator.hide(1);
        tutorialTeleportal1.hide(0);
        tutorialTeleportal1.startFade(300, 0, 0);
        tutorialTeleportal2.hide(0);
        tutorialTeleportal2.startFade(300, 0, 0);
    }
    else if (%step == 12)
    {
        %text = "Hit the bonus star, worth 400 points, to complete the tutorial.";
        tutorialTeleportal1.hide(1);
        tutorialTeleportal2.hide(1);
        tutorialTarget6.hide(0);
        tutorialTarget6.startFade(300, 0, 0);
        tutorialTarget6.activateAmbientEmitter(1);
    }
    if (playGuiTutorialText.getAlpha() == 0)
    {
        playGuiTutorialText.setText(%text);
        playGuiTutorialText.animateAlpha(1, 0, 150);
        playGuiTutorialText2.setText(%text2);
        playGuiTutorialText2.animateAlpha(1, 0, 150);
    }
    else
    {
        playGuiTutorialText.animateAlpha(0, 0, 150);
        playGuiTutorialText.schedule(150, setText, %text);
        playGuiTutorialText.schedule(150, animateAlpha, 1, 0, 150);
        playGuiTutorialText2.animateAlpha(0, 0, 150);
        playGuiTutorialText2.schedule(150, setText, %text2);
        playGuiTutorialText2.schedule(150, animateAlpha, 1, 0, 150);
    }
    $tutorialStep = %step;
}

function hideTutorialMessages()
{
    playGuiTutorialText.animateAlpha(0, 500, 150);
    playGuiTutorialText2.animateAlpha(0, 500, 150);
}

function tutorialTargetHit()
{
    if ($tutorialStep < 2)
    {
        return;
    }
    if ($tutorialStep == 7 || $tutorialStep == 8)
    {
        return;
    }
    $tutorialTargetHit = 1;
    hideTutorialMessages();
}

function tutorialPowerupHit()
{
    if ($tutorialStep != 7)
    {
        return;
    }
    $tutorialPowerupHit = 1;
    hideTutorialMessages();
}

function tutorialActivatePowerup()
{
    if ($tutorialStep != 8)
    {
        return;
    }
    $tutorialActivatePowerup = 1;
    tutorialBallStopped();
}

function tutorialAcceleratorHit()
{
    if ($tutorialStep != 10)
    {
        return;
    }
    $tutorialAcceleratorHit = 1;
    hideTutorialMessages();
}

function tutorialTeleportalHit()
{
    if ($tutorialStep != 11)
    {
        return;
    }
    $tutorialTeleportalHit = 1;
    hideTutorialMessages();
}

function tutorialBallStopped()
{
    if ($tutorialStep == 2)
    {
        setTutorialStep(3);
    }
    else if ($tutorialStep == 3)
    {
        if ($tutorialTargetHit)
        {
            setTutorialStep(4);
        }
    }
    else if ($tutorialStep == 4)
    {
        if ($tutorialTargetHit)
        {
            setTutorialStep(5);
        }
    }
    else if ($tutorialStep == 5)
    {
        if ($tutorialTargetHit)
        {
            setTutorialStep(6);
        }
    }
    else if ($tutorialStep == 6)
    {
        if ($tutorialTargetHit)
        {
            setTutorialStep(7);
        }
    }
    else if ($tutorialStep == 7)
    {
        if ($tutorialPowerupHit)
        {
            setTutorialStep(8);
        }
    }
    else if ($tutorialStep == 8)
    {
        if ($tutorialActivatePowerup)
        {
            setTutorialStep(9);
        }
    }
    else if ($tutorialStep == 9)
    {
        if ($tutorialTargetHit)
        {
            setTutorialStep(10);
        }
    }
    else if ($tutorialStep == 10)
    {
        if ($tutorialAcceleratorHit)
        {
            setTutorialStep(11);
        }
    }
    else if ($tutorialStep == 11)
    {
        setTutorialStep(12);
    }
}

function tutorialSpawnPowerup(%powerup)
{
    %powerup.setSkinName(MoneyBallPowerup.skin);
    %powerup.setRadarIcon(MoneyBallPowerup.radarIcon);
    %powerup.powerup = MoneyBallPowerup;
    %powerup.hide(0);
    %powerup.startFade(300, 0, 0);
    messageAll('MsgClientPowerupChange', "", %powerup.powerup.name);
}
