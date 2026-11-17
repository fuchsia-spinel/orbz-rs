$AI::checkRangeInterval = 600;
$AI::checkRangeMax = 1100;
$AI::checkRangeNumberToConsider = 20;
$AI::processBetweenTicksWait = 700;
$AI::minTicksBetweenAIProcess = 700;
$AI::lastProcessTick = 0;
$lastAiFire = getSimTime();

function AIConnection::aiScheduleNextShot(%this, %wait)
{
    %this.shotPhase = 1;
    if (!%wait)
    {
        %wait = getRandom(%this.minShotPause, %this.maxShotPause);
    }
    if (!%this.firstShotTaken)
    {
        %this.aiScheduleNextPowerupCheck();
        %this.firstShotTaken = 1;
    }
    cancel(%this.nextShotSchedule);
    %this.nextShotSchedule = %this.schedule(%wait, aiFire);
}

function AIConnection::aiScheduleNextPowerupCheck(%this)
{
    cancel(%this.nextPowerupCheck);
    %this.nextPowerupCheck = %this.schedule(getRandom(%this.minShotPause, %this.maxShotPause), aiPowerUpCheck);
}

function AIConnection::aiPowerUpCheck(%this)
{
    if (!$Game::roundInProgress)
    {
        return;
    }
    if (%this.storedPowerup !$= "")
    {
        %this.usePowerup();
    }
    %this.aiScheduleNextPowerupCheck();
}

function AIConnection::aiFire(%this)
{
    if (!$Game::roundInProgress)
    {
        %this.firstShotTaken = 0;
        return;
    }
    if (!%this.aiming || %this.freezeFrame)
    {
        %this.aiScheduleNextShot();
        return;
    }
    %this.aiAttemptShot();
}

function scaleTo(%value, %min, %max)
{
    if (%max > %min)
    {
        if (%value <= %min)
        {
            return 0;
        }
        if (%value >= %max)
        {
            return 1;
        }
        return (%value - %min) / (%max - %min);
    }
    else
    {
        if (%value >= %min)
        {
            return 0;
        }
        if (%value <= %max)
        {
            return -1;
        }
        return -((%value - %max) / (%min - %max));
    }
}

function testTargetScore(%ball, %t1)
{
    %score = 0;
    %distance = VectorLen(VectorSub(%ball.getPosition(), %t1.getPosition()));
    %dataBlockName = %t1.getDataBlock().getName();
    if (%dataBlockName $= "NormalTargetLow" || %dataBlockName $= "NormalTargetMid" || %dataBlockName $= "NormalTargetHigh")
    {
        if (%t1.targetPoints $= "")
        {
            %score -= 10000000;
        }
        else
        {
            %score += 1000 + (0.25 * %t1.targetPoints);
            %score -= 1 * %distance;
        }
    }
    else if (%dataBlockName $= "BonusTarget")
    {
        if (%t1.targetPoints $= "")
        {
            %score -= 10000000;
        }
        else
        {
            %score += 1000 + (0.25 * %t1.targetPoints);
            %score -= 1.25 * %distance;
        }
    }
    else if (%dataBlockName $= "PowerupTarget")
    {
        if (%t1.powerup $= "SuperShotPowerup")
        {
            %score -= 10000000;
        }
        else
        {
            %score -= %distance * 1.1;
        }
    }
    else if (%dataBlockName $= "TeleportalTarget" || %dataBlockName $= "AcceleratorTarget")
    {
        if (%t1.nbrLinks !$= "")
        {
            for (%i = 0; %i < %t1.nbrLinks; %i++)
            {
                %t1.linkScore = 0.15 * %t1.link[%i].targetPoints;
            }
            if (%t1.linkScore != 0)
            {
                %t1.linkScore += 1000;
            }
            %score += %t1.linkScore;
            %score -= 1 * %distance;
        }
        else
        {
            %t1.linkScore = 0;
            %score -= 100 * %distance;
        }
    }
    else if (%dataBlockName $= "TargetWayPoint")
    {
        if (%distance > 30 && %distance < 400)
        {
            %wayPointScore = %ball.client.aiWeightOfWayPoint(%t1, 1);
            if (%wayPointScore > 0)
            {
                %score -= %distance * 10;
                %score += %wayPointScore;
            }
            else
            {
                %score -= 10000000;
            }
        }
        else
        {
            %score -= 10000000;
        }
    }
    else
    {
        %score -= 50000000;
    }
    %score += getRandom(-%ball.client.starChoiceModifier, %ball.client.starChoiceModifier);
    return %score;
}

function AIConnection::aiWeightOfWayPoint(%this, %wayPoint, %weight)
{
    %score = 0;
    %weight *= 0.85;
    if (%wayPoint.nbrLinks !$= "")
    {
        for (%i = 0; %i < %wayPoint.nbrLinks; %i++)
        {
            if (%wayPoint.link[%i].targetPoints)
            {
                %incScore = %wayPoint.link[%i].targetPoints * %weight;
                %score += %incScore;
            }
            %score += %this.aiWeightOfWayPoint(%wayPoint.link[%i], %weight);
        }
    }
    return %score;
}

function AIConnection::canTargetBeHit(%this, %i)
{
    %target = %this.Ball.getGoodTarget(%i);
    %dataBlockName = %target.getDataBlock().getName();
    if (%dataBlockName $= "MagnetAttractTarget" || %dataBlockName $= "MagnetRepelTarget")
    {
        return 0;
    }
    if ($Game::nbrTargets < 7)
    {
        if (%dataBlockName $= "AcceleratorTarget" && %target.linkScore == 0 || %dataBlockName $= "TeleportalTarget" && %target.linkScore == 0 || %dataBlockName $= "PowerupTarget")
        {
            return 0;
        }
    }
    %nbrPowerSettings = 5;
    %powerArray[0] = 100;
    %powerArray[1] = 80;
    %powerArray[2] = 60;
    %powerArray[3] = 40;
    %powerArray[4] = 20;
    for (%loft = 0; %loft < 2; %loft++)
    {
        for (%pi = 0; %pi < %nbrPowerSettings; %pi++)
        {
            if (%loft == 0)
            {
                %idx = %pi;
            }
            else
            {
                %idx = %nbrPowerSettings - %pi - 1;
            }
            if (%this.Ball.canHitGoodTarget(%i, %powerArray[%idx], %loft))
            {
                return %powerArray[%idx];
            }
        }
    }
    return 0;
}

function AIConnection::selectTarget(%this)
{
    %nbrTargets = %this.Ball.getNumGoodTargets();
    for (%i = 0; %i < %nbrTargets; %i++)
    {
        if (%this.Ball.getGoodTarget(%i) !$= %this.lastTarget)
        {
            %power = %this.canTargetBeHit(%i);
            if (%power > 0)
            {
                %this.nextShotDir = %this.Ball.getAimGoodTarget(%i);
                %this.nextShotTarget = %this.Ball.getGoodTarget(%i);
                %this.nextShotPower = %power;
                return;
            }
        }
    }
    for (%count = 0; %count < 5; %count++)
    {
        %i = getRandom(0, %this.Ball.getNumGoodTargets() - 1);
        if (%this.Ball.getGoodTarget(%i) !$= %this.lastTarget)
        {
            %this.nextShotPower = getRandom(25, 100);
            %this.nextShotDir = %this.Ball.getRoughAimTarget(%i, %this.nextShotPower, getRandom(0, 1));
            if (%this.nextShotDir !$= "0 0 0")
            {
                %this.nextShotTarget = %this.Ball.getGoodTarget(%i);
                return;
            }
        }
    }
    %count = 0;
    %this.nextShotTarget = "";
    while (%count < 5)
    {
        %i = getRandom(0, %this.Ball.getNumGoodTargets() - 1);
        if (%this.Ball.getGoodTarget(%i) !$= %this.lastTarget)
        {
            %this.nextShotTarget = %this.Ball.getGoodTarget(%i);
            %count = 5;
        }
    }
    if (%this.nextShotTarget $= "")
    {
        %i = getRandom(0, %this.Ball.getNumGoodTargets() - 1);
        %this.nextShotTarget = %this.Ball.getGoodTarget(%i);
    }
    %targetPos = %this.nextShotTarget.getPosition();
    %ballPos = %this.Ball.getPosition();
    %posToShootAt = getWord(%targetPos, 0) SPC getWord(%targetPos, 1) SPC getWord(%targetPos, 2) + (1.25 * VectorLen(VectorSub(%targetPos, %ballPos)));
    %this.nextShotDir = VectorNormalize(VectorSub(%posToShootAt, %ballPos));
    %this.nextShotPower = 100;
}

function AIConnection::aiAttemptShot(%this)
{
    cancel(%this.nextShotSchedule);
    if (getSimTime() - $lastAiFire < 100)
    {
        %this.nextShotSchedule = %this.schedule(100, aiAttemptShot);
        return;
    }
    else
    {
        $lastAiFire = getSimTime();
    }
    if (%this.shotPhase == 1)
    {
        %this.Ball.findGoodTargets(0, 1200);
        if (%this.Ball.getNumGoodTargets() == 0)
        {
            %this.Ball.findGoodTargets(1200, 2000);
        }
        %this.nextShotSchedule = %this.schedule(getRandom(100, 150), aiAttemptShot);
        %this.shotPhase = 2;
    }
    else if (%this.shotPhase == 2)
    {
        %this.Ball.sortGoodTargets(0, "testTargetScore");
        %this.nextShotSchedule = %this.schedule(getRandom(100, 150), aiAttemptShot);
        %this.shotPhase = 3;
    }
    else if (%this.shotPhase == 3)
    {
        %this.selectTarget();
        %this.Ball.releaseGoodTargetsAll();
        %this.aiDoShot();
        %this.shotPhase = 1;
    }
}

function AIConnection::aiDoShot(%this)
{
    if (!$Game::aiStart)
    {
        cancel(%this.nextShotSchedule);
        %this.nextShotSchedule = %this.schedule(getRandom(100, 1000), aiDoShot);
        return;
    }
    if (!$Game::roundInProgress)
    {
        return;
    }
    if (%this.freezeFrame || !%this.aiming)
    {
        %this.aiScheduleNextShot();
        return;
    }
    if ($Pref::Server::BotTauntFrequency > 0)
    {
        %random = getRandom(100);
        if (%random < $Pref::Server::BotTauntFrequency)
        {
            serverCmdVoiceMessage(%this, -1);
        }
    }
    %this.lastTarget = %this.nextShotTarget;
    if (%this.lastTarget !$= "")
    {
        if (%this.lastTarget.getDataBlock().getName() $= "TeleportalTarget" && %this.lastTarget.link !$= "")
        {
            %this.lastTarget = %this.lastTarget.link;
        }
    }
    %dir = %this.nextShotDir;
    %power = getGaussianRandom(%this.nextShotPower, %this.shotPowerAccuracy, 0, 100);
    %initialVelocity = VectorScale(%dir, %power);
    %this.shootBall(%power, %initialVelocity);
    %this.aiScheduleNextShot();
}

function AIConnection::setLevel(%this, %level)
{
    if (%level < 1)
    {
        %level = 1;
    }
    if (%level > 4)
    {
        %level = 4;
    }
    if (%level == %this.level)
    {
        return;
    }
    %this.level = %level;
    if (%level == 1)
    {
        %this.minShotPause = 1000;
        %this.maxShotPause = 2000;
        %this.shotPowerAccuracy = 12;
        %this.starChoiceModifier = 300;
    }
    else if (%level == 2)
    {
        %this.minShotPause = 500;
        %this.maxShotPause = 1000;
        %this.shotPowerAccuracy = 8;
        %this.starChoiceModifier = 200;
    }
    else if (%level == 3)
    {
        %this.minShotPause = 250;
        %this.maxShotPause = 500;
        %this.shotPowerAccuracy = 4;
        %this.starChoiceModifier = 100;
    }
    else if (%level == 4)
    {
        %this.minShotPause = 0;
        %this.maxShotPause = 50;
        %this.shotPowerAccuracy = 0;
        %this.starChoiceModifier = 0;
    }
}

%i = 0;
$botName[%i] = "Weeble";
%i++;
$botName[%i] = "Yoya Bot";
%i++;
$botName[%i] = "The Wolfman";
%i++;
$botName[%i] = "King Arthur";
%i++;
$botName[%i] = "Snaptrap";
%i++;
$botName[%i] = "Snowface";
%i++;
$botName[%i] = "Starmute";
%i++;
$botName[%i] = "Power Mix";
%i++;
$botName[%i] = "ThrustBuster";
%i++;
$botName[%i] = "Astro-Streak";
%i++;
$botName[%i] = "Warbeak";
%i++;
$botName[%i] = "Drillbite";
%i++;
$botName[%i] = "Sidemaster";
%i++;
$botName[%i] = "Quickdash";
%i++;
$botName[%i] = "Sunlynx";
%i++;
$botName[%i] = "Topbar";
%i++;
$botName[%i] = "Mr Babo";
%i++;
$botName[%i] = "Kid Crunch";
%i++;
$botName[%i] = "Lucky Apple";
%i++;
$botName[%i] = "Cappy";
%i++;
$botName[%i] = "Crazy Weasel";
%i++;
$botName[%i] = "Banzai";
%i++;
$botName[%i] = "Spanky";
%i++;
$botName[%i] = "Toadie";
%i++;
$botName[%i] = "Skullster";
%i++;
$botName[%i] = "Hippo";
%i++;
$botName[%i] = "Ice Kool";
%i++;
$nbrBotNames = %i;

function addBot(%level)
{
    if ($Server::PlayerCount + $Server::BotCount >= $Pref::Server::MaxPlayers)
    {
        return;
    }
    %uniqueName = 0;
    while (!%uniqueName)
    {
        %n = getRandom($nbrBotNames - 1);
        %botName = $botName[%n];
        %uniqueName = 1;
        for (%i = 0; %i < ClientGroup.getCount(); %i++)
        {
            %client = ClientGroup.getObject(%i);
            %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
            if (%rawName $= %botName)
            {
                %uniqueName = 0;
            }
        }
    }
    // a match with a bot in it is never posted to the rank server: ranks come from people only
    $Game::botsInMatch = 1;
    %bot = aiAddPlayer(%botName);
    if (%level $= "")
    {
        %level = $Pref::Server::BotStartingLevel;
    }
    if (%level $= "")
    {
        %level = 2;
    }
    %bot.setLevel(%level);
}

function removeBot()
{
    if ($Server::ServerType $= "SinglePlayer")
    {
        return;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (%client.isAIControlled())
        {
            %client.schedule(10, delete);
            return;
        }
    }
}
