// How many bits each recorded entity property takes in a Momentum replay's frames, by class and property name.
//
// Mostly the game's SendProp sizes (the Playtest build's server.so): ints
// their bit count, floats 32 unless quantized, vectors three of those. Some
// differ, measured on the replays (docs/momentum-mtv.md): tick
// properties and some game times (the knife's smack, a grenade's timers, a
// dissolve's start) carry one more bit, model indexes are 32-bit hashes, the
// timer's run time is 72 bits, the view model's sequence 16, a coordinate's
// whole part 16.

/// A property's encoding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Width {
    /// A plain value of this many bits.
    Bits(u8),
    /// A 9-bit byte count, then the bytes.
    Text,
    /// Three of Source's bit coordinates, each two flags (whole part,
    /// fraction), then if either a sign, the whole part (16 bits, not
    /// Source's 14) and the fraction (5).
    Coords,
    /// Written by element: each recorded element names its number. A
    /// UtlVector's element 0 is its length (`length` bits), the rest items;
    /// a fixed array (`length` 0) has only items.
    Elements { length: u8, item: u8, number: Number },
}

/// How an element's number is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    UBitVar,
    Bits(u8),
}

const fn elements(length: u8, item: u8) -> Width {
    Width::Elements { length, item, number: Number::UBitVar }
}

/// `None`: a property not seen in the replays read so far.
pub fn width(class: &str, prop: &str) -> Option<Width> {
    use Width::Bits as B;
    let player = class == "CMomentumPlayer";
    // A spinning brush (func_rotating) sends its own origin and angles.
    let rotating = class == "CFuncRotating";
    Some(match prop {
        // The player's position is two plain floats and one; other entities'
        // are cell coordinates (5 + 5 bits a component).
        "m_vecOrigin" if player => B(64),
        "m_vecOrigin" if rotating => Width::Coords,
        "m_vecOrigin" => B(30),
        "m_vecOrigin[2]" => B(32),
        "m_angRotation" if explosive(class) => B(18),
        "m_angRotation" => B(39),
        "m_bSimulatedEveryTick"
        | "m_bClientSideAnimation"
        | "m_bCanAirJump"
        | "m_bRefreshAirJumpOnLand"
        | "m_bShouldIgnoreOffsetAndAccuracy"
        | "m_bBurstMode"
        | "m_bBeamActive"
        | "m_bPrimed"
        | "m_bNeedsRepress"
        | "m_bHandheldDestroyed"
        | "m_bIsChargeEnabled"
        | "m_bPinPulled"
        | "m_bRedraw" => B(1),
        "m_ubEFNoInterpParity" | "m_nViewModelIndex" | "m_nMuzzleFlashParity" | "m_iState" | "m_fInSpecialReload" => {
            B(2)
        }
        "m_nAnimationParity" | "m_nNewSequenceParity" | "m_nResetEventsParity" | "m_nDissolveType" => B(3),
        "m_dropTeleportState" | "m_iFireAngle" => B(4),
        "m_cellbits" | "m_iStickybombLimit" | "m_iStickybombCount" => B(5),
        "m_vecViewOffset[0]"
        | "m_vecViewOffset[1]"
        | "moveStatus"
        | "defragTimerFlags"
        | "m_flPlaybackRate"
        | "m_iClip1"
        | "m_nRenderMode"
        | "m_state"
        | "m_nMajorNum"
        | "m_nMinorNum"
        | "m_eRunStyle"
        | "m_nSegmentsCount"
        | "m_nSegmentCheckpointsCount" => B(8),
        "m_vecViewOffset[2]" | "m_nSkin" => B(10),
        "m_angRotation[0]" | "m_angRotation[1]" | "m_angRotation[2]" if rotating => B(13),
        "m_fFlags" | "m_angEyeAngles[0]" | "m_angEyeAngles[1]" => B(11),
        "m_cellX" | "m_cellY" | "m_cellZ" => B(12),
        "m_fEffects" => B(15),
        "m_trackId" | "m_nSequence" => B(16),
        "m_hActiveWeapon"
        | "m_hPrimaryTimer"
        | "m_hWeapon"
        | "m_hOwner"
        | "m_hOwnerEntity"
        | "moveparent"
        | "m_hEffectEntity"
        | "m_hOriginalLauncher" => B(23),
        "m_nModelIndex"
        | "m_nBody"
        | "m_clrModelPrimary"
        | "m_clrModelSecondary"
        | "m_clrRender"
        | "m_vecVelocity[0]"
        | "m_vecVelocity[1]"
        | "m_vecVelocity[2]"
        | "m_flGroundPositionZ"
        | "m_nPhysicalButtons"
        | "m_afButtonDisabled"
        | "m_afButtonForced"
        | "m_nButtonsToggled"
        | "m_iEarlyJumpTiming"
        | "wishVel[2]"
        | "acceleration"
        | "maxspeed"
        | "friction"
        | "m_flNextPrimaryAttack"
        | "m_flNextSecondaryAttack"
        | "m_flTimeWeaponIdle"
        | "m_flLifeTime"
        | "m_flStartWidth"
        | "m_flEndWidth"
        | "m_flRenderBottom"
        | "m_flRenderHeight"
        | "m_flRenderSafeHeight"
        | "m_flFadeInStart"
        | "m_flFadeInLength"
        | "m_flFadeOutModelStart"
        | "m_flFadeOutModelLength"
        | "m_flFadeOutStart" => B(32),
        "m_iLandTick" | "m_iJumpTick" | "hasteEndTick" | "damageBoostEndTick" | "slickEndTick" | "flightEndTick"
        | "defragTimerEndTick" | "m_nNextThinkTick" | "m_iChargeBeginTick" | "m_iCreateTick" | "m_flSmackTime"
        | "m_flThrowTime" | "m_flTimer" | "m_flDetonateTime" | "m_flStartTime" => B(33),
        "wishVel" => B(64),
        "m_dNetworkRunTime" => B(72),
        "m_vecMinsPreScaled" | "m_vecMaxsPreScaled" => B(96),
        "m_limitedRunSplitsB64" => Width::Text,
        "m_hMyWeapons" => elements(0, 23),
        "m_iReserveAmmo" => elements(0, 32),
        "m_hViewModel" => Width::Elements { length: 0, item: 23, number: Number::Bits(2) },
        "m_trackIds" => elements(3, 16),
        "m_renderMode" => elements(3, 32),
        "m_bCanSwitchPrimaryTimer" => elements(3, 1),
        "m_renderPoints" => elements(7, 64),
        _ => return None,
    })
}

/// Projectiles (server.so's DT_MomExplosive): rotation at 6 bits a component.
fn explosive(class: &str) -> bool {
    matches!(
        class,
        "CMomExplosive"
            | "CMomRocket"
            | "CMomStickybomb"
            | "CMomConcProjectile"
            | "CMomDFRocket"
            | "CMomDFGrenade"
            | "CMomDFPlasma"
            | "CMomDFBFGRocket"
    )
}
