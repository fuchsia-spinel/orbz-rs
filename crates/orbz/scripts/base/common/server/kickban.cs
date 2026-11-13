function kick(%client)
{
    %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
    messageAll('MsgAdminForce', 'The admin has kicked %1.', %rawName);
    %client.delete();
}

function ban(%client)
{
    %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
    messageAll('MsgAdminForce', 'The admin has banned %1.', %rawName);
    if (!%client.isAIControlled())
    {
        BanList::add(%client.guid, %client.getAddress(), $Pref::Server::BanTime);
    }
    %client.delete();
}
