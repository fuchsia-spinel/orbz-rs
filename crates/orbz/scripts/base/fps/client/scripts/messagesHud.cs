function messagesHud::hide(%this)
{
    %this.visible = 0;
}

function messagesHud::show(%this)
{
    %w = getWord($pref::Video::resolution, 0);
    %h = getWord(%this.getExtent(), 1);
    %x = 0;
    %y = getWord($pref::Video::resolution, 1) - %h;
    %this.resize(%x, %y, %w, %h);
    %this.visible = 1;
}

function messagesHud::addMessage(%this, %message)
{
    if (Canvas.getContent() != playGui.getId())
    {
        return;
    }
    messageScroll_addMessage(%this, %message);
}
