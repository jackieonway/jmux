// Local Messages fixture. No real model connection.
module.exports=function reply(res,body,text='local-reply'){
  const usage={input_tokens:10,output_tokens:1};
  const msg={role:'assistant',id:'msg_fixture_'+Date.now(),type:'message',model:body.model,usage,content:[],stop_reason:null};
  res.writeHead(200,{'Content-Type':'text/event-stream'});
  const send=(type,data)=>res.write(`event: ${type}\ndata: ${JSON.stringify({type,...data})}\n\n`);
  send('message_start',{message:msg});send('content_block_start',{index:0,content_block:{type:'text',text:''}});
  send('content_block_delta',{index:0,delta:{type:'text_delta',text}});send('content_block_stop',{index:0});
  send('message_delta',{delta:{stop_reason:'end_turn',stop_sequence:null},usage});send('message_stop',{});res.end();
};
