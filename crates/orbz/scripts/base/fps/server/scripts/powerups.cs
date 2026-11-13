$Game::globalPowerupClient = -1;
$Game::globalPowerupTimer = -1;

function deactivateGlobalPowerup()
{
    if ($Game::globalPowerupTimer == -1)
    {
        return;
    }
    cancel($Game::globalPowerupTimer);
    $Game::globalPowerupTimer = -1;
    $Game::globalPowerupClient.powerupDepleted();
    $Game::globalPowerupClient = -1;
}

datablock GameBaseData(GooberPowerup)
{
    name = "Curse of the Goober";
    bitmap = "fps/client/ui/orbz/powerupGoober.png";
    globalBitmap = "fps/client/ui/orbz/powerupGlobalGoober.png";
    globalSound = "globalGooberAudioProfile";
    skin = "goober";
    radarIcon = "fps/client/ui/orbz/radarGoober.png";
    activateSound = "gooberAudioProfile";
};

function GooberPowerup::activate(%this, %client)
{
    deactivateGlobalPowerup();
    $Game::globalPowerupClient = %client;
    $Game::globalPowerupTimer = %client.schedule(20000, "powerupDepleted");
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %c = ClientGroup.getObject(%i);
        if (%c != %client)
        {
            %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
            messageClient(%c, 'MsgClientGlobalPowerupActivated', '%1 activated %2!', %rawName, %this.name, %this.globalBitmap, %this.globalSound);
            if (!%c.spectator)
            {
                %c.Ball.setHeavy(1);
            }
        }
    }
}

function GooberPowerup::shootBall(%this, %client)
{
}

function GooberPowerup::targetHit(%this, %client, %target)
{
}

function GooberPowerup::ballStopped(%this, %client)
{
}

function GooberPowerup::deactivate(%this, %client)
{
    cancel($Game::globalPowerupTimer);
    $Game::globalPowerupTimer = -1;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %c = ClientGroup.getObject(%i);
        if (%c != %client)
        {
            messageClient(%c, 'MsgClientGlobalPowerupDeactivated', "");
            if (!%c.spectator)
            {
                %c.Ball.setHeavy(0);
            }
        }
    }
}

datablock GameBaseData(DemagnetizerPowerup)
{
    name = "De-Magnetizer";
    bitmap = "fps/client/ui/orbz/powerupDemag.png";
    skin = "demag";
    radarIcon = "fps/client/ui/orbz/radarDemag.png";
    activateSound = "demagAudioProfile";
};

function DemagnetizerPowerup::activate(%this, %client)
{
    %client.demagTimer = %client.schedule(20000, "powerupDepleted");
    %client.Ball.applyMagneticForces(0);
}

function DemagnetizerPowerup::shootBall(%this, %client)
{
}

function DemagnetizerPowerup::targetHit(%this, %client, %target)
{
}

function DemagnetizerPowerup::ballStopped(%this, %client)
{
}

function DemagnetizerPowerup::deactivate(%this, %client)
{
    cancel(%client.demagTimer);
    %client.Ball.applyMagneticForces(1);
}

datablock GameBaseData(FloaterPowerup)
{
    name = "Floater";
    bitmap = "fps/client/ui/orbz/powerupFloater.png";
    skin = "floater";
    radarIcon = "fps/client/ui/orbz/radarFloater.png";
    activateSound = "floaterAudioProfile";
};

function FloaterPowerup::activate(%this, %client)
{
    %client.Ball.setBuoyant(1);
    if (%client.aiming)
    {
        if (%client.Ball !$= "")
        {
            if (%client.Ball.isUnderWater())
            {
                %client.switchToFollowCamera();
            }
        }
    }
}

function FloaterPowerup::shootBall(%this, %client)
{
}

function FloaterPowerup::targetHit(%this, %client, %target)
{
}

function FloaterPowerup::ballStopped(%this, %client)
{
}

function FloaterPowerup::deactivate(%this, %client)
{
    %client.Ball.setBuoyant(0);
    if (%client.aiming)
    {
        if (%client.Ball !$= "")
        {
            if (%client.Ball.isUnderWater() || %client.Ball.isJustAboveWater())
            {
                %client.switchToFollowCamera();
            }
        }
    }
}

datablock GameBaseData(FreezeFramePowerup)
{
    name = "Freeze Frame";
    bitmap = "fps/client/ui/orbz/powerupFreezeFrame.png";
    globalBitmap = "fps/client/ui/orbz/powerupGlobalFreezeFrame.png";
    globalSound = "globalFreezeFrameAudioProfile";
    skin = "freezeFrame";
    radarIcon = "fps/client/ui/orbz/radarFreezeFrame.png";
    activateSound = "freezeFrameAudioProfile";
};

function FreezeFramePowerup::activate(%this, %client)
{
    deactivateGlobalPowerup();
    $Game::globalPowerupClient = %client;
    $Game::globalPowerupTimer = %client.schedule(10000, "powerupDepleted");
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %c = ClientGroup.getObject(%i);
        if (%c != %client)
        {
            %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
            messageClient(%c, 'MsgClientGlobalPowerupActivated', '%1 activated %2!', %rawName, %this.name, %this.globalBitmap, %this.globalSound);
            if (!%c.spectator)
            {
                %c.freezeFrame = 1;
                cancel(%c.acceleratorSchedule);
                cancel(%c.teleportalSchedule);
                if (%c.aiming)
                {
                    commandToClient(%c, 'attachCameraToBall');
                }
                else
                {
                    %c.oldVelocity = %c.Ball.getVelocity();
                    %c.Ball.freeze(1);
                }
            }
        }
    }
}

function FreezeFramePowerup::shootBall(%this, %client)
{
}

function FreezeFramePowerup::targetHit(%this, %client, %target)
{
}

function FreezeFramePowerup::ballStopped(%this, %client)
{
}

function FreezeFramePowerup::deactivate(%this, %client)
{
    cancel($Game::globalPowerupTimer);
    $Game::globalPowerupTimer = -1;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %c = ClientGroup.getObject(%i);
        if (%c != %client)
        {
            messageClient(%c, 'MsgClientGlobalPowerupDeactivated', "");
            if (!%c.spectator)
            {
                %c.freezeFrame = 0;
                if (%c.aiming)
                {
                    commandToClient(%c, 'aimFrom');
                }
                else
                {
                    %c.Ball.freeze(0);
                    %c.Ball.setVelocity(%c.oldVelocity);
                }
                if (%c.teleportal !$= "")
                {
                    %c.teleportalExit(%c.teleportal);
                }
                if (%c.accelerator !$= "")
                {
                    %c.acceleratorExit(%c.accelerator);
                }
            }
        }
    }
}

datablock GameBaseData(MoneyBallPowerup)
{
    name = "Money Shot";
    bitmap = "fps/client/ui/orbz/powerupMoneyShot.png";
    skin = "moneyShot";
    radarIcon = "fps/client/ui/orbz/radarMoneyShot.png";
    activateSound = "moneyShotAudioProfile";
};

function MoneyBallPowerup::activate(%this, %client)
{
}

function MoneyBallPowerup::shootBall(%this, %client)
{
}

function MoneyBallPowerup::targetHit(%this, %client, %target)
{
    %target.targetPoints = %target.targetPoints * 2;
    %client.powerupDepleted();
}

function MoneyBallPowerup::ballStopped(%this, %client)
{
}

function MoneyBallPowerup::deactivate(%this, %client)
{
}

datablock GameBaseData(StickyBallPowerup)
{
    name = "Sticky Ball";
    bitmap = "fps/client/ui/orbz/powerupStickyBall.png";
    skin = "stickyBall";
    radarIcon = "fps/client/ui/orbz/radarStickyBall.png";
    activateSound = "stickyShotAudioProfile";
};

function StickyBallPowerup::activate(%this, %client)
{
    %client.stickyTimer = %client.schedule(20000, "powerupDepleted");
    %client.Ball.setSticky(1);
}

function StickyBallPowerup::shootBall(%this, %client)
{
}

function StickyBallPowerup::targetHit(%this, %client, %target)
{
}

function StickyBallPowerup::ballStopped(%this, %client)
{
}

function StickyBallPowerup::deactivate(%this, %client)
{
    cancel(%client.stickyTimer);
    %client.Ball.schedule(100, setSticky, 0);
}

datablock GameBaseData(SuperShotPowerup)
{
    name = "Super Shot";
    bitmap = "fps/client/ui/orbz/powerupSuperShot.png";
    skin = "superShot";
    radarIcon = "fps/client/ui/orbz/radarSuperShot.png";
    activateSound = "superShotAudioProfile";
};

function SuperShotPowerup::activate(%this, %client)
{
}

function SuperShotPowerup::shootBall(%this, %client)
{
    %velocity = %client.Ball.getVelocity();
    %velocity = VectorScale(%velocity, 1.5);
    %client.Ball.setVelocity(%velocity);
    %client.powerupDepleted();
    return 1;
}

function SuperShotPowerup::targetHit(%this, %client, %target)
{
}

function SuperShotPowerup::ballStopped(%this, %client)
{
}

function SuperShotPowerup::deactivate(%this, %client)
{
}

datablock GameBaseData(TeleporterPowerup)
{
    name = "Teleporter";
    bitmap = "fps/client/ui/orbz/powerupTeleporter.png";
    globalSound = "globalTeleporterAudioProfile";
    skin = "teleporter";
    radarIcon = "fps/client/ui/orbz/radarTeleporter.png";
    activateSound = "teleporterAudioProfile";
};

function TeleporterPowerup::activate(%this, %client)
{
    deactivateGlobalPowerup();
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %c = ClientGroup.getObject(%i);
        if (%c != %client)
        {
            %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
            messageClient(%c, 'MsgClientGlobalPowerupActivated', '%1 activated %2!', %rawName, %this.name, "", %this.globalSound);
            if (!%c.spectator)
            {
                %c.startTeleport();
            }
        }
    }
    %client.powerupDepleted();
}

function TeleporterPowerup::shootBall(%this, %client)
{
}

function TeleporterPowerup::ballStopped(%this, %client)
{
}

function TeleporterPowerup::deactivate(%this, %client)
{
}
