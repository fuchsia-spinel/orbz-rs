datablock ParticleData(ballSplashMistParticle)
{
    texture = "~/data/shapes/ball/splash";
    dragCoefficient = "2";
    gravityCoefficient = -0.05;
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "500";
    lifetimeVarianceMS = "100";
    useInvAlpha = "0";
    spinRandomMin = -90;
    spinRandomMax = "100";
    textureName = "~/data/shapes/ball/splash";
    colors[0] = "0.0 0.8 1.0 1.0";
    colors[1] = "0.0 0.8 1.0 0.5";
    colors[2] = "0.0 0.8 1.0 0.0";
    sizes[0] = "0.5";
    sizes[1] = "0.8";
    sizes[2] = "1.8";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(ballSplashMistEmitter)
{
    ejectionPeriodMS = "5";
    periodVarianceMS = "0";
    ejectionVelocity = "10";
    velocityVariance = "5";
    ejectionOffset = "0";
    thetaMin = "85";
    thetaMax = "85";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    lifetimeMS = "300";
    particles = ballSplashMistParticle;
};

datablock ParticleData(ballSplashParticle)
{
    dragCoefficient = "1";
    gravityCoefficient = "0.2";
    inheritedVelFactor = "0.2";
    constantAcceleration = -0;
    lifetimeMS = "600";
    lifetimeVarianceMS = "0";
    colors[0] = "0.7 0.8 1.0 1.0";
    colors[1] = "0.7 0.8 1.0 0.5";
    colors[2] = "0.7 0.8 1.0 0.0";
    sizes[0] = "0.5";
    sizes[1] = "0.5";
    sizes[2] = "0.5";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(ballSplashEmitter)
{
    ejectionPeriodMS = "10";
    periodVarianceMS = "5";
    ejectionVelocity = "3";
    velocityVariance = "1";
    ejectionOffset = "0";
    thetaMin = "60";
    thetaMax = "80";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "1";
    lifetimeMS = "100";
    particles = ballSplashParticle;
};

datablock SplashData(ballSplash)
{
    numSegments = "15";
    ejectionFreq = "15";
    ejectionAngle = "60";
    ringLifetime = "0.7";
    lifetimeMS = "500";
    velocity = "10";
    startRadius = "0";
    acceleration = -3;
    texWrap = "5";
    texture = "~/data/shapes/ball/splash";
    emitter[0] = ballSplashEmitter;
    emitter[1] = ballSplashMistEmitter;
    colors[0] = "0.7 0.8 1.0 0.0";
    colors[1] = "0.7 0.8 1.0 0.3";
    colors[2] = "0.7 0.8 1.0 0.7";
    colors[3] = "0.7 0.8 1.0 0.0";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "0.8";
    times[3] = "1";
};

datablock ParticleData(ballDustParticle)
{
    textureName = "~/data/textures/particles/dust1";
    dragCoefficient = "2";
    gravityCoefficient = -0.01;
    inheritedVelFactor = "0.6";
    constantAcceleration = "0";
    lifetimeMS = "800";
    lifetimeVarianceMS = "400";
    useInvAlpha = "1";
    spinRandomMin = -50;
    spinRandomMax = "50";
    colors[0] = "1.0 1.0 1.0 0.3";
    colors[1] = "1.0 1.0 1.0 0.1";
    sizes[0] = "0.8";
    sizes[1] = "1.8";
    times[0] = "0.3";
    times[1] = "1";
};

datablock ParticleEmitterData(ballDustEmitter)
{
    ejectionPeriodMS = "15";
    periodVarianceMS = "5";
    ejectionVelocity = "0.4";
    velocityVariance = "0.2";
    ejectionOffset = "0";
    thetaMin = "20";
    thetaMax = "60";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    useEmitterColors = "1";
    particles = ballDustParticle;
};

datablock ParticleData(ballTrailParticle)
{
    textureName = "~/data/textures/particles/trail3";
    dragCoeffiecient = "0";
    gravityCoefficient = "0";
    inheritedVelFactor = "0";
    lifetimeMS = "300";
    lifetimeVarianceMS = "0";
    useInvAlpha = "0";
    spinRandomMin = "0";
    spinRandomMax = "0";
    colors[0] = "0.0 0.0 0.0 0.0";
    colors[1] = "1.0 1.0 0.2 1.0";
    colors[2] = "1.0 0.0 0.0 0.0";
    sizes[0] = "1";
    sizes[1] = "0.6";
    sizes[2] = "0.5";
    times[0] = "0";
    times[1] = "0.9";
    times[2] = "1";
};

datablock ParticleData(ballTrailParticleStars)
{
    textureName = "~/data/textures/particles/trail2";
    dragCoeffiecient = "0";
    gravityCoefficient = "0";
    inheritedVelFactor = "0.2";
    lifetimeMS = "3000";
    lifetimeVarianceMS = "1500";
    useInvAlpha = "0";
    spinRandomMin = -100;
    spinRandomMax = "100";
    colors[0] = "0.0 1.0 0.0 0.0";
    colors[1] = "1.0 1.0 0.1 1.0";
    colors[2] = "0.0 1.0 0.0 0.1";
    sizes[0] = "0.5";
    sizes[1] = "1.5";
    sizes[2] = "0.1";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
};

datablock ParticleData(ballTrailParticleEnigma)
{
    dragCoefficient = "2";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "1500";
    lifetimeVarianceMS = "0";
    useInvAlpha = "0";
    spinRandomMin = "0";
    spinRandomMax = "0";
    textureName = "~/data/textures/particles/trail10";
    spinSpeed = "0";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
    colors[0] = "0.000000 0.000000 1.000000 0.000000";
    colors[1] = "0.000000 0.3 1.000000 1.000000";
    colors[2] = "0.000000 0.5 1.000000 0.800000";
    sizes[0] = "0";
    sizes[1] = "1.7";
    sizes[2] = "1.2";
};

datablock ParticleData(ballTrailParticleTwirl)
{
    dragCoefficient = "2";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "1500";
    lifetimeVarianceMS = "0";
    useInvAlpha = "0";
    spinRandomMin = "0";
    spinRandomMax = "0";
    textureName = "~/data/textures/particles/trail10";
    spinSpeed = "0";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
    colors[0] = "1.000000 0.000000 0.000000 0.000000";
    colors[1] = "1.000000 0.000000 0.2 1.000000";
    colors[2] = "1.000000 0.000000 0.3 0.800000";
    sizes[0] = "0";
    sizes[1] = "1.3";
    sizes[2] = "1.7";
};

datablock ParticleData(ballTrailParticleFrac)
{
    dragCoefficient = "0";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0.1";
    constantAcceleration = "0";
    lifetimeMS = "1500";
    lifetimeVarianceMS = "0";
    useInvAlpha = "1";
    spinRandomMin = -270;
    spinRandomMax = "270";
    textureName = "~/data/textures/particles/trail11";
    spinSpeed = "320";
    times[0] = "0";
    times[1] = "0.1";
    times[2] = "1";
    colors[0] = "1.000000 0.000000 0.000000 0.000000";
    colors[1] = "1.000000 0.000000 0.000000 1.000000";
    colors[2] = "1.000000 0.000000 0.000000 0.800000";
    sizes[0] = "0.4";
    sizes[1] = "0.4";
    sizes[2] = "0.4";
};

datablock ParticleData(ballTrailParticleOpt)
{
    dragCoefficient = "0";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "1500";
    lifetimeVarianceMS = "0";
    useInvAlpha = "0";
    spinRandomMin = "0";
    spinRandomMax = "0";
    textureName = "~/data/textures/particles/trail13";
    spinSpeed = "0";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
    colors[0] = "0.000000 1.000000 1.000000 0.000000";
    colors[1] = "0.000000 1.000000 1.000000 1.000000";
    colors[2] = "0.000000 0.000000 1.000000 0.800000";
    sizes[0] = "2.5";
    sizes[1] = "2";
    sizes[2] = "1.5";
};

datablock ParticleData(ballTrailParticleCheese)
{
    dragCoefficient = "3";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0.1";
    constantAcceleration = "0";
    lifetimeMS = "1000";
    lifetimeVarianceMS = "500";
    useInvAlpha = "1";
    spinRandomMin = -100;
    spinRandomMax = "100";
    textureName = "~/data/textures/particles/dust1";
    spinSpeed = "50";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
    colors[0] = "1.000000 1.000000 0.000000 0.000000";
    colors[1] = "1.000000 0.900000 0.000000 1.000000";
    colors[2] = "1.000000 0.750000 0.000000 0.200000";
    sizes[0] = "3";
    sizes[1] = "1.2";
    sizes[2] = "1";
};

datablock ParticleData(ballTrailParticleVorpal)
{
    dragCoefficient = "0";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0.1";
    constantAcceleration = "0";
    lifetimeMS = "1500";
    lifetimeVarianceMS = "0";
    useInvAlpha = "0";
    spinRandomMin = "0";
    spinRandomMax = "0";
    textureName = "~/data/textures/particles/trail6";
    spinSpeed = "0";
    times[0] = "0";
    times[1] = "0.3";
    times[2] = "1";
    colors[0] = "0.000000 1.000000 0.000000 0.000000";
    colors[1] = "0.000000 1.000000 0.000000 1.000000";
    colors[2] = "0.000000 1.000000 0.000000 0.200000";
    sizes[0] = "1.5";
    sizes[1] = "1";
    sizes[2] = "1";
};

datablock ParticleData(ballTrailParticleRed)
{
    dragCoefficient = "0.1";
    gravityCoefficient = "0";
    windCoefficient = "0";
    inheritedVelFactor = "0.1";
    constantAcceleration = "0";
    lifetimeMS = "1500";
    lifetimeVarianceMS = "500";
    useInvAlpha = "0";
    spinRandomMin = -100;
    spinRandomMax = "100";
    textureName = "~/data/textures/particles/sparkle1";
    spinSpeed = "100";
    times[0] = "0";
    times[1] = "0.2";
    times[2] = "0.6";
    times[3] = "1";
    colors[0] = "1.000000 1.000000 0.000000 0.000000";
    colors[1] = "1.000000 0.800000 0.000000 1.000000";
    colors[2] = "1.000000 0.500000 0.000000 1.000000";
    colors[3] = "1.000000 0.200000 0.000000 1.000000";
    sizes[0] = "2.1";
    sizes[1] = "0.1";
    sizes[2] = "2.7";
    sizes[3] = "0.1";
};

datablock ParticleData(ballBubbleParticle)
{
    textureName = "~/data/textures/particles/trail4";
    dragCoeffiecient = "0";
    gravityCoefficient = "0";
    inheritedVelFactor = "0.2";
    lifetimeMS = "3000";
    lifetimeVarianceMS = "1500";
    useInvAlpha = "0";
    spinRandomMin = -100;
    spinRandomMax = "100";
    colors[0] = "0.2 1.0 1.0 0.8";
    colors[1] = "0.3 1.0 0.3 1.0";
    colors[2] = "0.2 0.2 1.0 0.2";
    sizes[0] = "0.5";
    sizes[1] = "1.5";
    sizes[2] = "0.1";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
};

datablock ParticleEmitterData(ballTrailEmitterInner)
{
    ejectionPeriodMS = "1";
    periodVarianceMS = "0";
    ejectionVelocity = "0";
    velocityVariance = "0";
    ejectionOffset = "0";
    thetaMin = "0";
    thetaMax = "0";
    phiVariance = "0";
    phiReferenceVel = "0";
    orientOnVelocity = "true";
    particles = ballTrailParticle;
    orientParticles = "true";
    useEmitterColors = "0";
};

datablock ParticleEmitterData(ballTrailEmitterStars)
{
    ejectionPeriodMS = "20";
    periodVarianceMS = "10";
    ejectionOffset = "5";
    ejectionVelocity = "10";
    velocityVariance = "5";
    thetaMin = "0";
    thetaMax = "20.25";
    phiVariance = "60.5";
    phiReferenceVel = "1";
    useEmitterColors = "0";
    particles = ballTrailParticleStars;
};

datablock ParticleEmitterData(ballTrailEnigma)
{
    ejectionPeriodMS = "3";
    periodVarianceMS = "0";
    ejectionOffset = "0";
    ejectionVelocity = "12";
    velocityVariance = "0";
    thetaMin = "90";
    thetaMax = "90";
    phiVariance = "360";
    phiReferenceVel = "0";
    orientParticles = "true";
    useEmitterColors = "0";
    particles = ballTrailParticleEnigma;
};

datablock ParticleEmitterData(ballTrailEmitterTwirl)
{
    ejectionPeriodMS = "3";
    periodVarianceMS = "0";
    ejectionOffset = "0";
    ejectionVelocity = "15";
    velocityVariance = "0";
    thetaMin = "90";
    thetaMax = "90";
    phiVariance = "0";
    phiReferenceVel = "360";
    orientParticles = "true";
    useEmitterColors = "0";
    particles = ballTrailParticleTwirl;
};

datablock ParticleEmitterData(ballTrailEmitterFrac)
{
    ejectionPeriodMS = "15";
    periodVarianceMS = "5";
    ejectionOffset = "0";
    ejectionVelocity = "10";
    velocityVariance = "10";
    thetaMin = "0";
    thetaMax = "90";
    phiVariance = "260";
    phiReferenceVel = "360";
    orientParticles = "true";
    orientOnVelocity = "true";
    useEmitterColors = "0";
    particles = ballTrailParticleFrac;
};

datablock ParticleEmitterData(ballTrailEmitterOpt)
{
    ejectionPeriodMS = "30";
    periodVarianceMS = "0";
    ejectionOffset = "0";
    ejectionVelocity = "0";
    velocityVariance = "0";
    thetaMin = "0";
    thetaMax = "0";
    phiVariance = "0";
    phiReferenceVel = "0";
    orientParticles = "true";
    useEmitterColors = "0";
    particles = ballTrailParticleOpt;
};

datablock ParticleEmitterData(ballTrailEmitterCheese)
{
    ejectionPeriodMS = "10";
    periodVarianceMS = "9";
    ejectionOffset = "0.2";
    ejectionVelocity = "10";
    velocityVariance = "10";
    thetaMin = "0";
    thetaMax = "15";
    phiVariance = "360";
    phiReferenceVel = "100";
    orientParticles = "true";
    orientOnVelocity = "true";
    useEmitterColors = "0";
    particles = ballTrailParticleCheese;
};

datablock ParticleEmitterData(ballTrailEmitterVorpal)
{
    ejectionPeriodMS = "30";
    periodVarianceMS = "0";
    ejectionOffset = "0";
    ejectionVelocity = "0";
    velocityVariance = "0";
    thetaMin = "0";
    thetaMax = "0";
    phiVariance = "0";
    phiReferenceVel = "0";
    orientParticles = "true";
    orientOnVelocity = "true";
    useEmitterColors = "0";
    particles = ballTrailParticleVorpal;
};

datablock ParticleEmitterData(ballTrailEmitterRed)
{
    ejectionPeriodMS = "8";
    periodVarianceMS = "2";
    ejectionOffset = "0";
    ejectionVelocity = "2";
    velocityVariance = "1";
    thetaMin = "0";
    thetaMax = "30";
    phiVariance = "360";
    phiReferenceVel = "100";
    orientParticles = "false";
    orientOnVelocity = "false";
    useEmitterColors = "0";
    particles = ballTrailParticleRed;
};

datablock ParticleEmitterData(ballBubbleEmitter)
{
    ejectionPeriodMS = "20";
    periodVarianceMS = "10";
    ejectionOffset = "5";
    ejectionVelocity = "10";
    velocityVariance = "5";
    thetaMin = "0";
    thetaMax = "20.25";
    phiVariance = "60.5";
    phiReferenceVel = "1";
    useEmitterColors = "0";
    particles = ballBubbleParticle;
};

datablock ParticleData(ChimneySmoke)
{
    textureName = "~/data/textures/particles/trail";
    dragCoeffiecient = "0";
    gravityCoefficient = -0.2;
    inheritedVelFactor = "0";
    lifetimeMS = "7000";
    lifetimeVarianceMS = "1000";
    useInvAlpha = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    colors[0] = "0.6 0.6 0.6 0.8";
    colors[1] = "0.6 0.6 0.6 0.4";
    colors[2] = "0.6 0.6 0.6 0.0";
    sizes[0] = "2";
    sizes[1] = "10";
    sizes[2] = "35";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
};

datablock ParticleEmitterData(ChimneySmokeEmitter)
{
    ejectionPeriodMS = "200";
    periodVarianceMS = "50";
    ejectionVelocity = "0.25";
    velocityVariance = "0.1";
    thetaMin = "0";
    thetaMax = "90";
    particles = ChimneySmoke;
};

datablock ParticleEmitterNodeData(ChimneySmokeEmitterNode)
{
    timeMultiple = "1";
};

datablock ParticleData(wf1Particle)
{
    dragCoefficient = "1";
    gravityCoefficient = "6";
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "4000";
    lifetimeVarianceMS = "500";
    useInvAlpha = "0";
    spinRandomMin = "0";
    spinRandomMax = "0";
    textureName = "fps/data/textures/particles/water1";
    spinSpeed = "0";
    times[0] = "0";
    times[1] = "0.6";
    times[2] = "1";
    colors[0] = "0.100000 0.100000 1.000000 0.700000";
    colors[1] = "0.300000 0.300000 1.000000 0.500000";
    colors[2] = "0.400000 0.400000 1.000000 0.400000";
    sizes[0] = "10";
    sizes[1] = "14";
    sizes[2] = "18";
    useEmitterColors = "0";
};

datablock ParticleEmitterData(Waterfall1Emitter)
{
    ejectionPeriodMS = "15";
    periodVarianceMS = "5";
    ejectionVelocity = "50";
    velocityVariance = "10";
    ejectionOffset = "1";
    thetaMin = "0";
    thetaMax = "30";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "0";
    orientOnVelocity = "1";
    particles = "wf1Particle";
};

datablock ParticleEmitterNodeData(Waterfall1EmitterNode)
{
    timeMultiple = "1";
};

datablock ParticleData(wf2Particle)
{
    dragCoefficient = "0.4";
    gravityCoefficient = -0.2;
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "3000";
    lifetimeVarianceMS = "1000";
    useInvAlpha = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    textureName = "fps/data/textures/particles/mist1";
    spinSpeed = "0";
    times[0] = "0";
    times[1] = "0.6";
    times[2] = "1";
    colors[0] = "0.100000 0.100000 1.000000 1.000000";
    colors[1] = "0.300000 0.300000 1.000000 0.500000";
    colors[2] = "0.400000 0.400000 1.000000 0.000000";
    sizes[0] = "10";
    sizes[1] = "14";
    sizes[2] = "18";
};

datablock ParticleEmitterData(Waterfall2Emitter)
{
    ejectionPeriodMS = "15";
    periodVarianceMS = "5";
    ejectionVelocity = "20";
    velocityVariance = "10";
    ejectionOffset = "0";
    thetaMin = "0";
    thetaMax = "90";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "0";
    orientOnVelocity = "0";
    particles = "wf2Particle";
};

datablock ParticleEmitterNodeData(Waterfall2EmitterNode)
{
    timeMultiple = "1";
};

datablock ParticleData(TargetHitParticle1)
{
    dragCoefficient = "0";
    gravityCoefficient = -0.30525;
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "300";
    lifetimeVarianceMS = "20";
    useInvAlpha = "0";
    colors[0] = "1.000000 1.000000 0.000000 1.0";
    colors[1] = "1.000000 1.000000 0.000000 0.5";
    colors[2] = "1.000000 1.000000 0.000000 0.000000";
    spinSpeed = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    textureName = "fps/data/textures/particles/burst1";
    sizes[0] = "3";
    sizes[1] = "2";
    sizes[2] = "1";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(TargetHit1Emitter)
{
    ejectionPeriodMS = "1";
    periodVarianceMS = "0";
    ejectionVelocity = "100";
    velocityVariance = "10";
    ejectionOffset = "1";
    thetaMin = "0";
    thetaMax = "90";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "1";
    orientOnVelocity = "0";
    particles = "TargetHitParticle1";
    lifetimeMS = "200";
};

datablock ParticleData(TargetHitParticle2)
{
    dragCoefficient = "0";
    gravityCoefficient = -0.30525;
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "300";
    lifetimeVarianceMS = "20";
    useInvAlpha = "0";
    colors[0] = "1.000000 0.500000 0.000000 1.0";
    colors[1] = "1.000000 0.500000 0.000000 1.0";
    colors[2] = "1.000000 0.500000 0.000000 0.000000";
    spinSpeed = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    textureName = "fps/data/textures/particles/burst1";
    sizes[0] = "3";
    sizes[1] = "2";
    sizes[2] = "1";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(TargetHit2Emitter)
{
    ejectionPeriodMS = "1";
    periodVarianceMS = "0";
    ejectionVelocity = "100";
    velocityVariance = "10";
    ejectionOffset = "1";
    thetaMin = "0";
    thetaMax = "90";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "1";
    orientOnVelocity = "0";
    particles = "TargetHitParticle2";
    lifetimeMS = "200";
};

datablock ParticleData(TargetHitParticle3)
{
    dragCoefficient = "0";
    gravityCoefficient = -0.30525;
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "300";
    lifetimeVarianceMS = "20";
    useInvAlpha = "0";
    colors[0] = "1.000000 0.000000 0.000000 1.0";
    colors[1] = "1.000000 0.000000 0.000000 1.0";
    colors[2] = "1.000000 0.000000 0.000000 0.000000";
    spinSpeed = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    textureName = "fps/data/textures/particles/burst1";
    sizes[0] = "3";
    sizes[1] = "2";
    sizes[2] = "1";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(TargetHit3Emitter)
{
    ejectionPeriodMS = "1";
    periodVarianceMS = "0";
    ejectionVelocity = "100";
    velocityVariance = "10";
    ejectionOffset = "1";
    thetaMin = "0";
    thetaMax = "90";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "1";
    orientOnVelocity = "0";
    particles = "TargetHitParticle3";
    lifetimeMS = "200";
};

datablock ParticleData(TargetHitParticle4)
{
    dragCoefficient = "0";
    gravityCoefficient = -0.30525;
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "300";
    lifetimeVarianceMS = "20";
    useInvAlpha = "0";
    colors[0] = "1.000000 0.000000 1.000000 1.0";
    colors[1] = "1.000000 0.000000 1.000000 1.0";
    colors[2] = "1.000000 0.000000 1.000000 0.000000";
    spinSpeed = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    textureName = "fps/data/textures/particles/burst1";
    sizes[0] = "3";
    sizes[1] = "2";
    sizes[2] = "1";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(TargetHit4Emitter)
{
    ejectionPeriodMS = "1";
    periodVarianceMS = "0";
    ejectionVelocity = "100";
    velocityVariance = "10";
    ejectionOffset = "1";
    thetaMin = "0";
    thetaMax = "90";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "1";
    orientOnVelocity = "0";
    particles = "TargetHitParticle4";
    lifetimeMS = "200";
};

datablock ParticleData(TargetHitParticle5)
{
    dragCoefficient = "0";
    gravityCoefficient = -0.30525;
    windCoefficient = "0";
    inheritedVelFactor = "0";
    constantAcceleration = "0";
    lifetimeMS = "300";
    lifetimeVarianceMS = "20";
    useInvAlpha = "0";
    colors[0] = "1.000000 1.000000 1.000000 1.0";
    colors[1] = "1.000000 1.000000 1.000000 1.0";
    colors[2] = "1.000000 1.000000 1.000000 0.000000";
    spinSpeed = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    textureName = "fps/data/textures/particles/burst1";
    sizes[0] = "3";
    sizes[1] = "2";
    sizes[2] = "1";
    times[0] = "0";
    times[1] = "0.5";
    times[2] = "1";
};

datablock ParticleEmitterData(TargetHit5Emitter)
{
    ejectionPeriodMS = "1";
    periodVarianceMS = "0";
    ejectionVelocity = "100";
    velocityVariance = "10";
    ejectionOffset = "1";
    thetaMin = "0";
    thetaMax = "90";
    phiReferenceVel = "0";
    phiVariance = "360";
    overrideAdvances = "0";
    orientParticles = "1";
    orientOnVelocity = "0";
    particles = "TargetHitParticle5";
    lifetimeMS = "200";
};

datablock ParticleData(BonusAmbientParticle1)
{
    textureName = "~/data/textures/particles/trail8";
    dragCoeffiecient = "0";
    gravityCoefficient = -0.1;
    inheritedVelFactor = "0";
    lifetimeMS = "3000";
    lifetimeVarianceMS = "1000";
    useInvAlpha = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    colors[0] = "1.0 0.1 1.0 1.0";
    colors[1] = "1.0 0.1 1.0 1.0";
    colors[2] = "1.0 0.1 1.0 0.0";
    sizes[0] = "6";
    sizes[1] = "4";
    sizes[2] = "4";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
};

datablock ParticleData(BonusAmbientParticle2)
{
    textureName = "~/data/textures/particles/trail9";
    dragCoeffiecient = "0";
    gravityCoefficient = -0.1;
    inheritedVelFactor = "0";
    lifetimeMS = "3000";
    lifetimeVarianceMS = "1000";
    useInvAlpha = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    colors[0] = "1.0 0.1 1.0 1.0";
    colors[1] = "1.0 0.1 1.0 1.0";
    colors[2] = "1.0 0.1 1.0 0.0";
    sizes[0] = "6";
    sizes[1] = "4";
    sizes[2] = "4";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
};

datablock ParticleData(BonusAmbientParticle3)
{
    textureName = "~/data/textures/particles/trail10";
    dragCoeffiecient = "0";
    gravityCoefficient = -0.1;
    inheritedVelFactor = "0";
    lifetimeMS = "3000";
    lifetimeVarianceMS = "1000";
    useInvAlpha = "0";
    spinRandomMin = -30;
    spinRandomMax = "30";
    colors[0] = "1.0 0.1 1.0 1.0";
    colors[1] = "1.0 0.1 1.0 1.0";
    colors[2] = "1.0 0.1 1.0 0.0";
    sizes[0] = "6";
    sizes[1] = "4";
    sizes[2] = "4";
    times[0] = "0";
    times[1] = "0.4";
    times[2] = "1";
};

datablock ParticleEmitterData(BonusAmbientEmitter)
{
    ejectionPeriodMS = "15";
    periodVarianceMS = "5";
    ejectionVelocity = "100";
    velocityVariance = "40";
    thetaMin = "0";
    thetaMax = "0";
    orientParticles = "1";
    orientOnVelocity = "1";
    particles = BonusAmbientParticle1 TAB BonusAmbientParticle2 TAB BonusAmbientParticle3;
};
