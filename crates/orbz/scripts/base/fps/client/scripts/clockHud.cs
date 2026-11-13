function clockHud::hide(%this)
{
    %w = getWord(%this.getExtent(), 0);
    %h = getWord(%this.getExtent(), 1);
    %x = getWord($pref::Video::resolution, 0);
    %y = getWord($pref::Video::resolution, 1) - %h - 5;
    %this.resize(%x, %y, %w, %h);
}

function clockHud::show(%this)
{
    %w = getWord(%this.getExtent(), 0);
    %h = getWord(%this.getExtent(), 1);
    %x = getWord($pref::Video::resolution, 0) - %w - 5;
    %y = getWord($pref::Video::resolution, 1) - %h - 5;
    %this.animatePosition(%x, %y, 0, 0, 1);
}
