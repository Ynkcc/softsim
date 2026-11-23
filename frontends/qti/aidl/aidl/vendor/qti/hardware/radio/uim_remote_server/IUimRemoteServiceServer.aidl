package vendor.qti.hardware.radio.uim_remote_server;

import vendor.qti.hardware.radio.uim_remote_server.IUimRemoteServiceServerResponse;
import vendor.qti.hardware.radio.uim_remote_server.IUimRemoteServiceServerIndication;

@VintfStability
interface IUimRemoteServiceServer {
  void setCallback(IUimRemoteServiceServerResponse response, IUimRemoteServiceServerIndication indication);
  oneway void uimRemoteServiceServerApduReq(int token, int apduType, in byte[] command);
  oneway void uimRemoteServiceServerConnectReq(int token, int maxMsgSize);
  oneway void uimRemoteServiceServerDisconnectReq(int token);
  oneway void uimRemoteServiceServerPowerReq(int token, boolean powerOn);
  oneway void uimRemoteServiceServerResetSimReq(int token);
  oneway void uimRemoteServiceServerSetTransferProtocolReq(int token, int protocol);
  oneway void uimRemoteServiceServerTransferAtrReq(int token);
  oneway void uimRemoteServiceServerTransferCardReaderStatusReq(int token);
}
