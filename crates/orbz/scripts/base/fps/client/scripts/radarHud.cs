function radarHud::toggle(%this)
{
    %newState = %this.state + 1;
    if (%newState > 3)
    {
        %newState = 0;
    }
    %this.setState(%newState);
    $pref::player::radarState = %newState;
}

function radarHud::setState(%this, %state, %dontAnimate)
{
    %x = getWord(%this.getPosition(), 0);
    %y = getWord(%this.getPosition(), 1);
    %w = getWord(%this.getExtent(), 0);
    %h = getWord(%this.getExtent(), 1);
    %animateRate = 0;
    if (%state == 1)
    {
        %h = 160;
        %w = 160;
        %this.resize(%x, %y, %w, %h);
        radarCtrl.resize(%x + 5, %y + 5, %w - 10, %h - 10);
        %x = getWord($pref::Video::resolution, 0) - %w - 5;
    }
    else if (%state == 2)
    {
        %h = 210;
        %w = 210;
        %x = getWord($pref::Video::resolution, 0) - %w - 5;
        %animateRate = 1900;
    }
    else if (%state == 3)
    {
        %h = 260;
        %w = 260;
        %x = getWord($pref::Video::resolution, 0) - %w - 5;
        %animateRate = 1750;
    }
    else
    {
        %x = getWord($pref::Video::resolution, 0);
    }
    if (%dontAnimate)
    {
        %this.resize(%x, %y, %w, %h);
        radarCtrl.resize(%x + 5, %y + 5, %w - 10, %h - 10);
    }
    else
    {
        if (%x != getWord(%this.getPosition(), 0) || %y != getWord(%this.getPosition(), 1))
        {
            %this.animatePosition(%x, %y, 0, 0, 1);
            radarCtrl.animatePosition(%x + 5, %y + 5, 0, 0, 1);
        }
        if (%w != getWord(%this.getExtent(), 0) || %h != getWord(%this.getExtent(), 1))
        {
            %this.animateExtent(%w, %h, 0, 0, 1);
            radarCtrl.animateExtent(%w - 10, %h - 10, 0, 0, 1);
        }
    }
    %this.state = %state;
}
