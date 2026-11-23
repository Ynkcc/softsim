package vendor.qti.hardware.radio.uim_remote_server;
@VintfStability
interface IUimRemoteServiceServerResponse {
  oneway void uimRemoteServiceServerApduResponse(int token, int result, in byte[] response);
  oneway void uimRemoteServiceServerConnectResponse(int token, int sapConnectRsp, int maxMsgSize);
  oneway void uimRemoteServiceServerDisconnectResponse(int token);
  oneway void uimRemoteServiceServerErrorResponse(int token);
  oneway void uimRemoteServiceServerPowerResponse(int token, int result);
  oneway void uimRemoteServiceServerResetSimResponse(int token, int result);
  oneway void uimRemoteServiceServerTransferAtrResponse(int token, int result, in byte[] atr);
  oneway void uimRemoteServiceServerTransferCardReaderStatusResponse(int token, int result, int status);
  oneway void uimRemoteServiceServerTransferProtocolResponse(int token, int result);
}
