function SAD(%password)
{
    if (%password !$= "")
    {
        commandToServer('SAD', %password);
    }
}

function SADSetPassword(%password)
{
    commandToServer('SADSetPassword', %password);
}

function SADSetHost(%playerName)
{
    commandToServer('SADSetHost', %playerName);
}

function SADKick(%playerName)
{
    commandToServer('SADKick', %playerName);
}

function SADResetServer()
{
    commandToServer('SADResetServer');
}

function SADSetMaxPlayers(%maxPlayers)
{
    commandToServer('SADSetMaxPlayers', %maxPlayers);
}

function SADAddBot(%level)
{
    commandToServer('SADAddBot', %level);
}

function SADRemoveBot()
{
    commandToServer('SADRemoveBot');
}

function SADRemoveBotByName(%botName)
{
    commandToServer('SADRemoveBotByName', %botName);
}

function SADRemoveAllBots()
{
    commandToServer('SADRemoveAllBots');
}

function SADSetBotLevel(%botName, %newLevel)
{
    commandToServer('SADSetBotLevel', %botName, %newLevel);
}

function SADSetBotAutoLevel(%autoLevel)
{
    commandToServer('SADSetBotAutoLevel', %autoLevel);
}

function SADSetBotStartingLevel(%startingLevel)
{
    commandToServer('SADSetBotStartingLevel', %startingLevel);
}

function SADSetBotTauntFrequency(%freq)
{
    commandToServer('SADSetBotTauntFrequency', %freq);
}

function clientCmdSyncClock(%time)
{
    HudClock.setTime(%time);
}

function GameConnection::prepDemoRecord(%this)
{
    %this.demoChatLines = HudMessageVector.getNumLines();
    for (%i = 0; %i < %this.demoChatLines; %i++)
    {
        %this.demoChatText[%i] = HudMessageVector.getLineText(%i);
        %this.demoChatTag[%i] = HudMessageVector.getLineTag(%i);
        echo("Chat line " @ %i @ ": " @ %this.demoChatText[%i]);
    }
}

function GameConnection::prepDemoPlayback(%this)
{
    for (%i = 0; %i < %this.demoChatLines; %i++)
    {
        HudMessageVector.pushBackLine(%this.demoChatText[%i], %this.demoChatTag[%i]);
    }
    Canvas.setContent(playGui);
}
