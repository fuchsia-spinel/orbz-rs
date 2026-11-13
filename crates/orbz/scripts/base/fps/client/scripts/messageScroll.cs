$messageScrollMutex = 0;

function messageScroll_addMessage(%ctrl, %message)
{
    schedule(0, 0, messageScroll_addMessage2, %ctrl, %message);
}

function messageScroll_addMessage2(%ctrl, %message)
{
    if (%ctrl.direction $= "up")
    {
        %pos = "0 " @ getWord(%ctrl.getExtent(), 1);
    }
    else
    {
        %pos = "0 0";
    }
    %textCtrl =     new GuiTextCtrl()
    {
        profile = %ctrl.profile;
        hAlign = "width";
        position = %pos;
        alpha = "1.0";
        text = %message;
        slot = "0";
    };;
    %ctrl.add(%textCtrl);
    %x = getWord(%ctrl.getPosition(), 0);
    %y = getWord(%ctrl.getPosition(), 1);
    %w = getWord(%ctrl.getExtent(), 0);
    %h = getWord(%ctrl.getExtent(), 1);
    %ctrl.resize(%x, %y, %w, %h);
    %textCtrl.animateAlpha(0, %ctrl.fadeDelay, %ctrl.fadeDuration);
    %ctrl.schedule(%ctrl.fadeDelay + %ctrl.fadeDuration + 100, remove, %textCtrl);
    %textCtrl.schedule(%ctrl.fadeDelay + %ctrl.fadeDuration + 200, delete);
    %dirFactor = 1;
    if (%ctrl.direction $= "up")
    {
        %dirFactor = -1;
    }
    %count = %ctrl.getCount();
    for (%i = 0; %i < %count; %i++)
    {
        %childCtrl = %ctrl.getObject(%i);
        %childCtrl.slot++;
        if (%ctrl.direction $= "up")
        {
            %y = getWord(%ctrl.getExtent(), 1) - (%ctrl.lineHeight * %childCtrl.slot);
        }
        else
        {
            %y = %ctrl.lineHeight * %childCtrl.slot;
        }
        %x = getWord(%childCtrl.getPosition(), 0);
        %childCtrl.animatePosition(%x, %y, 0, 0, %ctrl.scrollRate);
    }
}

function messageScroll_clear(%ctrl)
{
    %count = %ctrl.getCount();
    for (%i = 0; %i < %count; %i++)
    {
        %child = %ctrl.getObject(0);
        %ctrl.remove(%child);
        %child.delete();
    }
}
