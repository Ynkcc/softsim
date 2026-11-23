package vendor.qti.hardware.radio.uim_remote_server;
@VintfStability
interface IUimRemoteServiceServerIndication {
  oneway void uimRemoteServiceServerDisconnectIndication(int disconnectType);
  oneway void uimRemoteServiceServerStatusIndication(int status);
}
