/*
 * The E-Call radio, shared by the pendant and the receiver modem: TI's own
 * CC1312R PHY "Narrowband, 9.6 kbps, 2-GFSK, 17.1 kHz RX Bandwidth"
 * (radioconfig setting_tc594, "9.6 kbps, 2-GFSK, 2.4 kHz deviation for
 * 863-930 MHz band. Needs to be used with TCXO.") at 869.225 MHz, the centre
 * of the 869.200-869.250 MHz social-alarm band (vigil-ecall radio.rs), +10 dBm.
 *
 * The radio's CRC and length field are off: the firmware sends the frame of
 * vigil-ecall frame.rs byte for byte (length byte, fields, MIC, CRC-16/CCITT-FALSE
 * computed by ecall_frame.c), so the format on air does not depend on the
 * radio's own CRC settings. target/*_main.c set bUseCrc = 0 and bVarLen = 0.
 */
const commonRf = system.getScript("/ti/prop_rf/prop_rf_common.js");

const RF = scripting.addModule("/ti/drivers/RF");
if (system.deviceData.board && system.deviceData.board.components.RF) {
    RF.$hardware = system.deviceData.board.components.RF;
}

const customStack = scripting.addModule("/ti/devices/radioconfig/custom");
const narrowband = {
    args: {
        freqBand: "868",
        phyType868: "2gfsk48kbpstcxo",
        carrierFrequency: 869.225,
        txPower: "10",
        codeExportConfig: {}
    }
};
const phy = commonRf.addPropPhy(customStack, narrowband, true);
phy.$name = "RF_Ecall_Narrowband";
phy.codeExportConfig.useMulti = false;

const rfDesign = scripting.addModule("ti/devices/radioconfig/rfdesign");
const rfDesignSettings = system.getScript("/ti/common/lprf_rf_design_settings.js").rfDesignSettings;
for (const setting in rfDesignSettings) {
    rfDesign[setting] = rfDesignSettings[setting];
}

const device = scripting.addModule("ti/devices/CCFG");
const ccfgSettings = system.getScript("/ti/common/lprf_ccfg_settings.js").ccfgSettings;
for (const setting in ccfgSettings) {
    device[setting] = ccfgSettings[setting];
}
