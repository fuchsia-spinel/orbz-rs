function gameTipsHud::hide(%this, %fade)
{
    if (%fade $= "")
    {
        %fade = 0;
    }
    if (%fade)
    {
        %this.animateAlpha(0, 0, 500);
    }
    else
    {
        %this.setAlpha(0);
    }
    if (%this.respawnTimerActivated)
    {
        %this.cancelRespawnTimer();
    }
}

function gameTipsHud::show(%this, %fadeOut, %force)
{
    if (%this.respawnTimerActivated)
    {
        %this.cancelRespawnTimer();
    }
    if (%fadeOut $= "")
    {
        %fadeOut = 1;
    }
    if (%force $= "")
    {
        %force = 0;
    }
    %w = getWord(%this.getExtent(), 0);
    // the text starts 48 down; the rest is the room under its last line, so it does not touch the rounded bottom edge
    %h = getWord(gameTipsText.getExtent(), 1) + 48 + 28;
    %x = getWord(%this.getPosition(), 0);
    %y = getWord($pref::Video::resolution, 1) - 5 - %h;
    %this.resize(%x, %y, %w, %h);
    gameTipsHud.setText("Game Tips");
    if (%force || $pref::Game::gameTips || $Client::tutorialMode)
    {
        %this.setAlpha(0);
        %this.animateAlpha(1, 0, 250);
        if (%fadeOut)
        {
            %this.schedule(2000, animateAlpha, 0, 10000, 1000);
        }
    }
    else
    {
        %this.hide();
    }
}

function gameTipsHud::load(%this, %file)
{
    %fo =     new FileObject();;
    %fo.openForRead("fps/client/help/" @ %file @ ".hfl");
    %text = "";
    while (!%fo.isEOF())
    {
        %line = %fo.readLine();
        %text = %text @ %line @ "\n";
    }
    %fo.delete();
    gameTipsText.clear();
    gameTipsText.setText(%text);
    gameTipsText.forceReflow();
}

function gameTipsHud::showStartMatch(%this)
{
    if ($Client::singlePlayer)
    {
        gameTipsText.clear();
        %challenge = $Client::challenge;
        %text = "<just:center><font:Arial Rounded MT Bold:22>Challenge #" @ %challenge + 1 @ "<font:Arial Rounded MT Bold:16>\n";
        %text = %text @ $Client::challengeDesc @ "\n";
        if ($Client::challengeTip !$= "")
        {
            %text = %text @ "\n<font:Arial Rounded MT Bold:22>Tips<font:Arial Rounded MT Bold:16>\n";
            %text = %text @ $Client::challengeTip @ "\n";
        }
        %text = %text @ "\n<font:Arial Rounded MT Bold:22>High Score<font:Arial Rounded MT Bold:16>\n";
        if ($Client::challengeHighScore > 0)
        {
            %text = %text @ $Client::challengeHighScore @ " points\n";
        }
        else
        {
            %text = %text @ "None\n";
        }
        if ($Client::challengeHighScore < $Client::challengeBronze)
        {
            %text = %text @ "(" @ $Client::challengeBronze @ " for a Bronze Medal)\n";
        }
        else if ($Client::challengeHighScore < $Client::challengeSilver)
        {
            %text = %text @ "(" @ $Client::challengeSilver @ " for a Silver Medal)\n";
        }
        else if ($Client::challengeHighScore < $Client::challengeGold)
        {
            %text = %text @ "(" @ $Client::challengeGold @ " for a Gold Medal)\n";
        }
        gameTipsText.setText(%text);
        gameTipsText.forceReflow();
    }
    else
    {
        %this.load("startMatch");
    }
    %this.show();
}

function gameTipsHud::showTimeExpiring(%this)
{
    if ($Client::singlePlayer)
    {
        %this.load("challengeEnding");
    }
    else
    {
        %this.load("timeExpiring");
    }
    %this.show();
}

function gameTipsHud::showPowerup(%this, %bitmap)
{
    if (strstr(%bitmap, "Demag") != -1)
    {
        %this.load("demag");
    }
    else if (strstr(%bitmap, "Floater") != -1)
    {
        %this.load("floater");
    }
    else if (strstr(%bitmap, "FreezeFrame") != -1)
    {
        %this.load("freezeFrame");
    }
    else if (strstr(%bitmap, "Goober") != -1)
    {
        %this.load("goober");
    }
    else if (strstr(%bitmap, "MoneyShot") != -1)
    {
        %this.load("moneyShot");
    }
    else if (strstr(%bitmap, "StickyBall") != -1)
    {
        %this.load("stickyShot");
    }
    else if (strstr(%bitmap, "SuperShot") != -1)
    {
        %this.load("superShot");
    }
    else if (strstr(%bitmap, "Teleporter") != -1)
    {
        %this.load("teleporter");
    }
    else
    {
        gameTipsText.clear();
    }
    %this.show();
}

function gameTipsHud::showLeaveMissionArea(%this)
{
    %this.load("missionArea");
    %this.rawText = gameTipsText.getText();
    %this.respawnTime = 30;
    %this.updateRespawnTime();
    %this.show(0, 1);
    gameTipsHud.setText("Warning");
    %this.respawnTimerActivated = 1;
}

function gameTipsHud::updateRespawnTime(%this)
{
    %text = strreplace(%this.rawText, "<seconds>", %this.respawnTime);
    gameTipsText.clear();
    gameTipsText.setText(%text);
    gameTipsText.forceReflow();
    %this.respawnTime--;
    if (%this.respawnTime < 0)
    {
        schedule(100, 0, alxPlay, globalTeleporterAudioProfile);
        commandToServer('respawn');
        %this.rawText = "";
    }
    else
    {
        %this.updateSchedule = %this.schedule(1000, updateRespawnTime);
    }
}

function gameTipsHud::cancelRespawnTimer(%this)
{
    cancel(%this.updateSchedule);
    %this.respawnTimerActivated = 0;
}
