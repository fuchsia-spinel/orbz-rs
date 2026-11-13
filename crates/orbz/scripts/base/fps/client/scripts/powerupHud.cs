function commonPowerupHudSet(%ctrl, %bitmap)
{
    %ctrl.stop();
    %ctrl.rewind();
    %x = getWord(%ctrl.getPosition(), 0);
    %y = getWord(%ctrl.getPosition(), 1);
    %ctrl.animatePosition(%x, 5, 0, 200, 0);
}

function commonPowerupHudClear(%ctrl)
{
    %x = getWord(%ctrl.getPosition(), 0);
    %y = getWord(%ctrl.getPosition(), 1);
    %ctrl.animatePosition(%x, -70, 0, 200, 0);
    %ctrl.stop();
}

function powerupHud::show(%this, %bitmap)
{
    powerupHudBitmap.setBitmap(%bitmap);
    commonPowerupHudSet(%this, %bitmap);
}

function powerupHud::hide(%this)
{
    commonPowerupHudClear(%this);
}

function globalPowerupHud::show(%this, %bitmap)
{
    globalPowerupHudBitmap.setBitmap(%bitmap);
    commonPowerupHudSet(%this, %bitmap);
}

function globalPowerupHud::hide(%this)
{
    commonPowerupHudClear(%this);
}
