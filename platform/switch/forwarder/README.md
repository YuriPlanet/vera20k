# Switch HOME forwarder

This forwarder uses the Switch launcher from [wiliwili](https://github.com/xfangfang/wiliwili/tree/88e5876bea9502d06f46a8656e3530684d3aaf7d/scripts/switch-forwarder) (GPLv3, see [LICENSE-GPL](../../../LICENSE-GPL)), derived from [switchbrew/nx-hbloader](https://github.com/switchbrew/nx-hbloader) (see [LICENSE-ISC](LICENSE-ISC)).

VERA20K sets the default NRO path to `sdmc:/switch/vera20k/vera20k-client.nro` and returns to HOME on a normal NRO exit. The Switch build generates the embedded NSP with the same title ID and save data owner as the standalone client. The generated NSP and local device keys are excluded from Git.
