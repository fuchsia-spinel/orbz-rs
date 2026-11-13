function serverCmdSAD(%client, %password)
{
    if (%password !$= "" && %password $= $Pref::Server::AdminPassword)
    {
        %client.isAdmin = 1;
        %client.isSuperAdmin = 1;
        %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
        messageAll('MsgAdminForce', %rawName @ " is now an Admin.", %client);
    }
}

function serverCmdSADSetPassword(%client, %password)
{
    if (%client.isSuperAdmin)
    {
        $Pref::Server::AdminPassword = %password;
    }
}

function serverCmdSADSetHost(%client, %playerName)
{
    if (!%client.isAdmin)
    {
        return;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %newHost = ClientGroup.getObject(%i);
        %rawName = stripChars(detag(getTaggedString(%newHost.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (%playerName $= %rawName)
        {
            if (!%newHost.isHost && !%newHost.isAIControlled())
            {
                setHost(%newHost);
            }
            return;
        }
    }
    error("Unable to locate player named " @ %playerName);
}

function serverCmdSADKick(%client, %playerName)
{
    if (!%client.isAdmin)
    {
        return;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %kickClient = ClientGroup.getObject(%i);
        %rawName = stripChars(detag(getTaggedString(%kickClient.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (%playerName $= %rawName)
        {
            if (%kickClient == %client)
            {
                return;
            }
            if (%kickClient.isHost)
            {
                setHost(%client);
            }
            kick(%kickClient);
            return;
        }
    }
    error("Unable to locate player named " @ %playerName);
}

function serverCmdSADSetMaxPlayers(%client, %maxPlayers)
{
    if (!%client.isAdmin)
    {
        return;
    }
    if (%maxPlayers > 10)
    {
        %maxPlayers = 10;
    }
    if (%maxPlayers < ClientGroup.getCount())
    {
        %maxPlayers = ClientGroup.getCount();
    }
    $Pref::Server::MaxPlayers = %maxPlayers;
}

function serverCmdSADResetServer(%client)
{
    if (!%client.isAdmin)
    {
        return;
    }
    if (!$Server::Dedicated)
    {
        return;
    }
    %count = ClientGroup.getCount();
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %kickClient[%i] = ClientGroup.getObject(%i);
    }
    for (%i = 0; %i < %count; %i++)
    {
        if (%kickClient[%i] != %client)
        {
            kick(%kickClient[%i]);
        }
    }
    kick(%client);
}

function serverCmdSADAddBot(%client, %level)
{
    if (!%client.isAdmin)
    {
        return;
    }
    addBot(%level);
}

function serverCmdSADRemoveBot(%client)
{
    if (!%client.isAdmin)
    {
        return;
    }
    removeBot();
}

function serverCmdSADRemoveBotByName(%client, %botName)
{
    if (!%client.isAdmin)
    {
        return;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %bot = ClientGroup.getObject(%i);
        %rawName = stripChars(detag(getTaggedString(%bot.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (%bot.isAIControlled() && %botName $= %rawName)
        {
            %bot.schedule(10, delete);
            return;
        }
    }
}

function serverCmdSADRemoveAllBots(%client)
{
    if (!%client.isAdmin)
    {
        return;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (%client.isAIControlled())
        {
            %client.schedule(10, delete);
        }
    }
}

function serverCmdSADSetBotLevel(%client, %botName, %newLevel)
{
    if (!%client.isAdmin)
    {
        return;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %bot = ClientGroup.getObject(%i);
        %rawName = stripChars(detag(getTaggedString(%bot.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (%bot.isAIControlled() && %botName $= %rawName)
        {
            %bot.setLevel(%newLevel);
            return;
        }
    }
}

function serverCmdSADSetBotAutoLevel(%client, %autoLevel)
{
    if (!%client.isAdmin)
    {
        return;
    }
    $Pref::Server::BotAutoLevel = %autoLevel;
}

function serverCmdSADSetBotStartingLevel(%client, %startingLevel)
{
    if (!%client.isAdmin)
    {
        return;
    }
    $Pref::Server::BotStartingLevel = %startingLevel;
}

function serverCmdSADSetBotTauntFrequency(%client, %freq)
{
    if (!%client.isAdmin)
    {
        return;
    }
    if (%freq < 0 || %freq > 100)
    {
        return;
    }
    $Pref::Server::BotTauntFrequency = %freq;
}

function serverCmdSADSetFloodProtection(%client, %enabled)
{
    if (!%client.isAdmin)
    {
        return;
    }
    $Pref::Server::FloodProtectionEnabled = %enabled;
}

function serverCmdTeamMessageSent(%client, %text)
{
    if (strlen(%text) >= $Pref::Server::MaxChatLen)
    {
        %text = getSubStr(%text, 0, $Pref::Server::MaxChatLen);
    }
    chatMessageTeam(%client, %client.team, '\x04%1: %2', %client.name, %text);
}

function serverCmdMessageSent(%client, %text)
{
    if (strlen(%text) >= $Pref::Server::MaxChatLen)
    {
        %text = getSubStr(%text, 0, $Pref::Server::MaxChatLen);
    }
    %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
    %sectionIndex = 0;
    %cont = 1;
    %msg = "";
    %lineIndex = 0;
    %textPos = 0;
    %textLength = strlen(%text);
    %justInCaseCounter = 0;
    while (%textPos < %textLength)
    {
        %section = getSection(%text, %sectionIndex, " ");
        %textPos = %textPos + strlen(%section) + 1;
        if (%msg !$= "")
        {
            %msg = %msg @ " ";
        }
        %msg = %msg @ %section;
        if (strlen(%msg) > 50)
        {
            %msgLine[%lineIndex] = %msg;
            %lineIndex++;
            %msg = "";
        }
        %sectionIndex++;
        if (%textPos >= %textLength)
        {
            %cont = 0;
        }
        %justInCaseCounter++;
        if (%justInCaseCounter > 100)
        {
            %cont = 0;
        }
    }
    if (%msg !$= "")
    {
        %msgLine[%lineIndex] = %msg;
        %lineIndex++;
    }
    for (%i = 0; %i < %lineIndex; %i++)
    {
        schedule(%i * 500, 0, chatMessageAll, %client, '%1 says "%2"', %rawName, %msgLine[%i]);
    }
}
