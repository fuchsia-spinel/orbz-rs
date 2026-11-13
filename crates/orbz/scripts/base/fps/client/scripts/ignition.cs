function getMachineGUID()
{
    ignitionOpen();
    $Ignition::machineGUID = ignitionGetMachineGUID();
    ignitionClose();
    return $Ignition::machineGUID;
}

function startIgnition(%key, %callback)
{
    $Ignition::callback = %callback;
    $Ignition::header = "";
    $Ignition::message = "";
    $Ignition::registered = 0;
    $Ignition::userName = "Guest";
    ignitionOpen();
    ignitionRegisterProduct(%key);
    $Ignition::checkSchedule = schedule(1000, 0, checkIgnition);
}

function checkIgnition()
{
    %status = ignitionGetRegistrationStatus();
    if (%status == 9)
    {
        schedule(100, 0, checkIgnition);
        return;
    }
    $Ignition::userName = ignitionGetUserName();
    $Ignition::message = "Please contact\ntechnical support.";
    if (%status == 1)
    {
        $Ignition::header = "* Operation Successful *";
    }
    else if (%status == 2)
    {
        $Ignition::header = "* Ignition Not Open *";
    }
    else if (%status == 3)
    {
        $Ignition::header = "* Illegal Arguments *";
    }
    else if (%status == 4)
    {
        $Ignition::header = "* Registration Complete *";
        $Ignition::message = "Enjoy the game,\n" @ $Ignition::userName @ "!";
        $Ignition::registered = 1;
    }
    else if (%status == 5)
    {
        $Ignition::header = "* Authentication Failed *";
    }
    else if (%status == 6)
    {
        $Ignition::header = "* Expired Product Key *";
    }
    else if (%status == 7)
    {
        $Ignition::header = "* Product Key Mismatch *";
    }
    else if (%status == 8)
    {
        $Ignition::header = "* Date Out Of Range *";
    }
    else if (%status == 10)
    {
        $Ignition::header = "* Invalid Product Key *";
        $Ignition::message = "Please re-enter your key\nand try again.";
    }
    else if (%status == 11)
    {
        $Ignition::header = "* Product Key Disabled *";
    }
    else if (%status == 12)
    {
        $Ignition::header = "* Unable To Find Server *";
        $Ignition::message = "Check internet connection\nand try again.";
    }
    else if (%status == 13)
    {
        $Ignition::header = "* Internal Server Error *";
    }
    else if (%status == 14)
    {
        $Ignition::header = "* User Cancelled Operation *";
    }
    if ($Ignition::callback !$= "")
    {
        eval($Ignition::callback);
    }
    ignitionClose();
}

function cancelIgnition()
{
    ignitionCancelRegistration();
    ignitionClose();
}
