function scoreDetailHud::hide(%this)
{
    %this.visible = 0;
}

function scoreDetailHud::show(%this)
{
    %w = 400;
    %h = (getWord($pref::Video::resolution, 1) / 2) - 100;
    %x = (getWord($pref::Video::resolution, 0) / 2) - (%w / 2);
    %y = 0;
    %this.resize(%x, %y, %w, %h);
    %this.visible = 1;
}

function scoreDetailHud::set(%this, %unused1, %unused2, %conTargBonus, %conTargHit, %distBonus, %multiHitBonus)
{
    %msgDelay = 0;
    if (%multiHitBonus)
    {
        %message = "Multiple-hit bonus!  (+" @ %multiHitBonus @ ")";
        if (%msgDelay > 0)
        {
            %this.schedule(%msgDelay, fireMessage, %message);
        }
        else
        {
            %this.fireMessage(%message);
        }
        %msgDelay += 300;
    }
    if (%conTargBonus)
    {
        %message = %conTargHit @ "-in-a-row bonus!  (+" @ %conTargBonus @ ")";
        if (%msgDelay > 0)
        {
            %this.schedule(%msgDelay, fireMessage, %message);
        }
        else
        {
            %this.fireMessage(%message);
        }
        %msgDelay += 300;
    }
    if (%distBonus)
    {
        %message = "Long-shot bonus!  (+" @ %distBonus @ ")";
        if (%msgDelay > 0)
        {
            %this.schedule(%msgDelay, fireMessage, %message);
        }
        else
        {
            %this.fireMessage(%message);
        }
        %msgDelay += 300;
    }
}

function scoreDetailHud::fireMessage(%this, %message)
{
    %y = getWord(%this.getPosition(), 1);
    %w = getWord(%this.getExtent(), 0);
    %h = getWord(%this.getExtent(), 1);
    %ctrl =     new GuiTextCtrl()
    {
        profile = "messagesHudProfile";
        extent = %w @ " 0";
        hAlign = "center";
        position = "0 " @ %h - 30;
    };;
    %this.add(%ctrl);
    %ctrl.setText(%message);
    %x = getWord(%ctrl.getPosition(), 0);
    %ctrl.animatePosition(%x, 0, 0, 1500, 0);
    %ctrl.setAlpha(1);
    %ctrl.animateAlpha(0, 750, 1000);
    %this.schedule(1850, remove, %ctrl);
    %ctrl.schedule(1950, delete);
}
